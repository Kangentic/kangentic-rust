/**
 * Puts the members in that a spec left out of a row, by the shapes of `shapes.mjs`, which says where they come from
 * and why. The two scripts that run in a page take it as text, so it uses nothing from outside itself.
 */
export function makeFill(shapes, note) {
  /**
   * Words a spec wrote that no type of the original has, each with the one its main process sends in that place. Nothing
   * in `src/renderer` compares with either of the two, so a page of the original draws the same for both.
   */
  const SENT_AS = { 'api-key': 'api_key', transcript: 'live' };

  /** A value of a spec as the type has it, where the original's page reads both the same. */
  function asTyped(value, empty, words, isSwitch) {
    // The database keeps a switch as 0 or 1, and a spec can seed it so.
    if (isSwitch && (value === 0 || value === 1)) return value === 1;
    // Nothing, where the type has a text or a number. A page of the original breaks on nothing in the place of a list, and
    // a spec can want that.
    if (value === null && typeof empty === 'string' && !empty.startsWith('[')) return JSON.parse(empty);
    if (typeof value === 'string' && words && !words.includes(value) && words.includes(SENT_AS[value])) return SENT_AS[value];
    return value;
  }

  const isObject = (value) => value !== null && typeof value === 'object';

  /** The one shape of a union a value can have, by the members that tell them apart. */
  function shapeInUnion(any, value) {
    // A switch the value lacks reads as off, and a word it lacks says nothing.
    const canBe = (words, member) => (
      typeof words[0] === 'boolean' ? words.includes(member ?? false) : member === undefined || words.includes(member)
    );
    if (Array.isArray(value)) return any.find((shape) => shape.list) ?? 0;
    const objects = any.filter((shape) => shape.object !== undefined);
    const fitting = objects.filter(({ object }) => shapes.types[object].every(([name, , , words]) => (
      !words || canBe(words, asTyped(value[name], undefined, words, false))
    )));
    // A switch that is on names its shape. The others that fit only do not have it.
    const isNamed = ({ object }) => shapes.types[object].some(([name, , , words]) => words?.[0] === true && value[name] === true);
    const named = fitting.filter(isNamed);
    const chosen = named.length > 0 ? named : fitting;
    // With two that fit, what is missing in one can be right in the other.
    return chosen.length === 1 ? chosen[0] : 0;
  }

  /** Gives the same value back when nothing is missing. What a spec wrote itself stays as it is. */
  function filled(value, shape) {
    if (!shape || !isObject(value)) return value;
    if (shape.any) return filled(value, shapeInUnion(shape.any, value));
    if (shape.list) return each(value, shape.list);
    if (shape.values) {
      // An empty `Set` in the place of a `Map` has the same `size` and the same answer to `has`.
      if (value instanceof Set && value.size === 0) return new Map();
      return Array.isArray(value) ? value : each(value, shape.values);
    }
    if (Array.isArray(value) || value instanceof Map || value instanceof Set) return value;
    let made = null;
    for (const [name, inner, empty, words, isSwitch] of shapes.types[shape.object]) {
      const before = value[name];
      let after = before;
      if (before === undefined) {
        if (empty === null) note('no-empty-value', name);
        else if (typeof empty === 'string') after = JSON.parse(empty);
      } else {
        after = filled(asTyped(before, empty, words, isSwitch), inner);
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
