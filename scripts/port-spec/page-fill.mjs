/**
 * Puts the members in that a spec left out of a row, by the shapes of `shapes.mjs`, which says where they come from
 * and why. The two scripts that run in a page take it as text, so it uses nothing from outside itself.
 */
export function makeFill(shapes, note) {
  const isObject = (value) => value !== null && typeof value === 'object';

  /** The one shape of a union a value can have, by the members that tell them apart. */
  function shapeInUnion(any, value) {
    if (Array.isArray(value)) return any.find((shape) => shape.list) ?? 0;
    const objects = any.filter((shape) => shape.object !== undefined);
    const fitting = objects.filter(({ object }) => shapes.types[object].every(([name, , , words]) => (
      !words || !(name in value) || words.includes(value[name])
    )));
    // With two that fit, what is missing in one can be right in the other.
    return fitting.length === 1 ? fitting[0] : 0;
  }

  /** Gives the same value back when nothing is missing. What a spec wrote itself stays as it is. */
  function filled(value, shape) {
    if (!shape || !isObject(value)) return value;
    if (shape.any) return filled(value, shapeInUnion(shape.any, value));
    if (shape.list) return each(value, shape.list);
    if (shape.values) return Array.isArray(value) ? value : each(value, shape.values);
    if (Array.isArray(value) || value instanceof Map || value instanceof Set) return value;
    let made = null;
    for (const [name, inner, empty] of shapes.types[shape.object]) {
      const before = value[name];
      let after = before;
      if (before === undefined) {
        if (empty === null) note('no-empty-value', name);
        else if (typeof empty === 'string') after = JSON.parse(empty);
      } else {
        after = filled(before, inner);
      }
      if (after !== before) {
        made = made ?? { ...value };
        made[name] = after;
      }
    }
    return made ?? value;
  }

  function each(value, shape) {
    if (value instanceof Map) {
      const entries = [...value].map(([name, one]) => [name, filled(one, shape)]);
      return entries.some(([name, one]) => one !== value.get(name)) ? new Map(entries) : value;
    }
    if (value instanceof Set) return value;
    const names = Object.keys(value);
    if (names.every((name) => filled(value[name], shape) === value[name])) return value;
    if (Array.isArray(value)) return value.map((one) => filled(one, shape));
    return Object.fromEntries(names.map((name) => [name, filled(value[name], shape)]));
  }

  return filled;
}
