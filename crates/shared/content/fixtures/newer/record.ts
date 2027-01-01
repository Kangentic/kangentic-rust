// What came after 0.74.0. It is recorded from a clone of the desktop repo: scripts/port-record.mjs, `--original`.
import { DESIGNER_BREATH_MS, DESIGNER_FADE_OUT_MS, anchorDesignerBreath } from '../../../../../src/shared/artifacts/designer-sign';

class Breath { startTime = 0; }

/** The start that a breath gets on a page whose clock began then. */
function breathStart(timeOrigin: number): number {
  const before = ['performance', 'CSSAnimation'].map((name) => [name, Object.getOwnPropertyDescriptor(globalThis, name)] as const);
  Object.defineProperty(globalThis, 'performance', { value: { timeOrigin }, configurable: true });
  Object.defineProperty(globalThis, 'CSSAnimation', { value: Breath, configurable: true });
  try {
    const breath = new Breath();
    anchorDesignerBreath({ getAnimations: () => [breath] } as unknown as Element);
    return breath.startTime;
  } finally {
    for (const [name, descriptor] of before) {
      if (descriptor) Object.defineProperty(globalThis, name, descriptor);
      else Reflect.deleteProperty(globalThis, name);
    }
  }
}

export default {
  'designer-sign-times': { call: (): number[] => [DESIGNER_BREATH_MS, DESIGNER_FADE_OUT_MS], inputs: [[]] },
  'designer-breath-start': {
    call: breathStart,
    inputs: [1, 4999.9, 5001, 1_798_000_001_234.5, 1_798_000_003_734.5].map((timeOrigin): [number] => [timeOrigin]),
  },
};
