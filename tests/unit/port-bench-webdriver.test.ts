import { describe, expect, it } from 'vitest';
import { keySteps, mouseSteps, openWebKitWindow } from '../../scripts/port-bench/webdriver.mjs';

describe('the client of WebKitWebDriver', () => {
  it('holds what belongs to a key around it, and lets go in the other order', () => {
    const steps = keySteps({ key: 'B', modifiers: 2 + 8 });
    expect(steps.map(({ type, value }: { type: string; value: string }) => [type, value.codePointAt(0)!.toString(16)])).toEqual([
      ['keyDown', 'e009'], ['keyDown', 'e008'], ['keyDown', '42'], ['keyUp', '42'], ['keyUp', 'e008'], ['keyUp', 'e009'],
    ]);
  });

  it('moves to the place before it presses there, in whole pixels', () => {
    const [move, press] = mouseSteps('mousePressed', { x: 10.6, y: 3.2 });
    expect(move).toMatchObject({ type: 'pointerMove', x: 11, y: 3 });
    expect(press).toEqual({ type: 'pointerDown', button: 0 });
    expect(mouseSteps('mouseMoved', { x: 1, y: 1 })).toHaveLength(1);
  });

  it('starts nothing outside of the test container, because it ends programs', async () => {
    await expect(openWebKitWindow({ executable: process.execPath, env: {} })).rejects.toThrow('in the test container only');
  });
});
