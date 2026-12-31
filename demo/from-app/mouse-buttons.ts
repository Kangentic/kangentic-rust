/**
 * The mouse buttons a hotkey can be, by the three numbers a browser names them with. A copy of the
 * app's own.
 * `tests/unit/port-demo-parts.test.ts` holds it equal to the original.
 */

/** `button` is `MouseEvent.button`, and `flag` its bit in `MouseEvent.buttons`. */
const BINDABLE_MOUSE_BUTTONS: ReadonlyArray<{ token: string; button: number; flag: number }> = [
  { token: 'Mouse:Middle', button: 1, flag: 4 },
  { token: 'Mouse:Back', button: 3, flag: 8 },
  { token: 'Mouse:Forward', button: 4, flag: 16 },
];

export function heldMouseTokens(buttons: number): string[] {
  return BINDABLE_MOUSE_BUTTONS.filter((entry) => (buttons & entry.flag) !== 0).map((entry) => entry.token);
}

export function mouseComboToButton(combo: string): number | null {
  return BINDABLE_MOUSE_BUTTONS.find((entry) => entry.token === combo)?.button ?? null;
}
