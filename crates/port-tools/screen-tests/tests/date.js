// Moves the date of a page by `shift` milliseconds. A test that sees the computer's date passes in one week and fails in another:
// "Resets Dec 21" has a year in it after New Year. Time goes on from there as it does everywhere.
(shift) => {
  const RealDate = Date;
  const now = () => RealDate.now() + shift;
  const moved = new Proxy(RealDate, {
    construct: (target, given, newTarget) => Reflect.construct(target, given.length === 0 ? [now()] : given, newTarget),
    apply: () => new RealDate(now()).toString(),
    get: (target, key) => (key === 'now' ? now : Reflect.get(target, key)),
  });
  RealDate.prototype.constructor = moved;
  globalThis.Date = moved;
}
