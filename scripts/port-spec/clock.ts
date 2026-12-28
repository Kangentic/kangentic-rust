/**
 * The date of the screen tests. A case that reads the computer's date passes in one week and fails in another: "Resets
 * Dec 21" has a year in it after New Year. So the test and its page both live on the day `port-spec.mjs` names, and time
 * goes on from there as it does everywhere.
 */

/**
 * Moves the date by `shift` milliseconds, in this process or in a page. Playwright sends the text of this function to
 * the page, so it uses nothing from outside itself. `page.clock` puts its own date over this one.
 */
export function moveDate(shift: number): void {
  const RealDate = Date;
  const now = (): number => RealDate.now() + shift;
  const moved = new Proxy(RealDate, {
    construct: (target, given, newTarget) => Reflect.construct(target, given.length === 0 ? [now()] : given, newTarget),
    apply: () => new RealDate(now()).toString(),
    get: (target, key) => (key === 'now' ? now : Reflect.get(target, key)),
  });
  RealDate.prototype.constructor = moved;
  globalThis.Date = moved;
}

/** How far the date has to move so that it is `date` now. */
export function shiftTo(date: string): number {
  const wanted = new Date(date).getTime();
  if (Number.isNaN(wanted)) throw new Error(`${date} is not a date`);
  return wanted - Date.now();
}
