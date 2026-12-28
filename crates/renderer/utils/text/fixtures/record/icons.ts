// The icons a user picks: their names, their drawings, and how the ones a board needs get loaded.
import * as React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { ALL_ICONS } from '../../../../../../src/renderer/utils/icon-catalog';
import * as registry from '../../../../../../src/renderer/utils/icon-registry';
import { ColumnGlyph, getSwimlaneIconName, getUsedIcons, shortcutIcon } from '../../../../../../src/renderer/utils/swimlane-icons';
import { seeded } from './random';

const random = seeded(51);

/** FNV-1a over the UTF-8 bytes, so 2,000 drawings take a line each. */
function hash(text: string): number {
  let value = 0x811c9dc5;
  for (const byte of Buffer.from(text, 'utf8')) value = Math.imul(value ^ byte, 0x01000193) >>> 0;
  return value;
}

/** An icon as React draws it: its own classes, then what is inside its `<svg>`. */
function drawn(component: React.ElementType): string {
  const markup = renderToStaticMarkup(React.createElement(component));
  const [, attributes, inside] = /^<svg ([^>]*)>(.*)<\/svg>$/.exec(markup) as RegExpExecArray;
  const classes = (/class="lucide ([^"]*)"/.exec(attributes) as RegExpExecArray)[1];
  return `${classes}\n${inside.replace(/><\/\w+>/g, '/>')}`;
}

const oddNames = ['', 'x', 'Grid2X2', 'aBCd', 'ABC', 'A1B', 'a1b2C3', 'camelCase', 'Ünder', 'éA', 'İstanbul', 'with-dash', 'With Space', 'ΑΒΓ', '9Z'];
const storedNames = [
  ...registry.LEGACY_ICON_NAMES.keys(), ...registry.CORE_ICONS.keys(), 'rocket', 'bug', 'no-such-icon', 'Rocket', '',
];
const lane = () => ({
  id: random.pick(['a', 'b', 'c', 'd']),
  icon: random.pick([null, '', 'rocket', 'circle-alert', 'layers', 'no-such-icon', 'unlink', 'zap']),
  role: random.pick([null, 'todo', 'done']),
});
type Lane = ReturnType<typeof lane>;
const roles = [null, 'todo', 'done'];

/** What the registry says before the catalog is there, while it loads, and after. */
async function load(names: (string | null)[]) {
  const said = () => names.map((name) => ({
    icon: registry.resolveIcon(name) ? drawn(registry.resolveIcon(name) as React.ElementType) : null,
    pending: registry.isIconPending(name),
    shortcut: drawn(shortcutIcon(name)),
    lanes: roles.map((role) => getSwimlaneIconName({ icon: name, role } as Parameters<typeof getSwimlaneIconName>[0])),
  }));
  const heard: string[] = [];
  registry.subscribeIconCatalog(() => { heard.push(`one ${registry.getIconCatalogVersion()}`); });
  const leave = registry.subscribeIconCatalog(() => { heard.push('two'); });
  leave();
  const before = said();
  const waits = names.map((name) => registry.ensureIcons(['zap', null, name]) !== null);
  const isLoaded = registry.getLoadedIconCatalog() !== null;
  await registry.ensureIcons(['rocket']);
  await registry.loadIconCatalog();
  return {
    before, waits, isLoaded, heard,
    after: said(),
    isLoadedAfter: registry.getLoadedIconCatalog() !== null,
    waitsAfter: names.map((name) => registry.ensureIcons([name]) !== null),
  };
}

export default {
  'icon-catalog': {
    call: () => ALL_ICONS.map(({ name, label, component }) => `${name}|${label}|${hash(drawn(component))}`),
    inputs: [[]],
  },
  'icon-names': {
    call: (name: string) => ({
      kebab: registry.toKebabCase(name), label: registry.toDisplayLabel(name), canonical: registry.canonicalIconName(name),
    }),
    inputs: [...oddNames, ...registry.LEGACY_ICON_NAMES.keys()].map((name) => [name]),
  },
  'icon-registry': { call: load, inputs: [[[...storedNames, null]]] },
  'used-icons': {
    call: (lanes: Lane[], excludeId?: string) => [...getUsedIcons(lanes as unknown as Parameters<typeof getUsedIcons>[0], excludeId)],
    inputs: Array.from({ length: 80 }, () => [Array.from({ length: random.below(6) }, lane), random.pick([null, 'a', 'b'])]),
  },
  'column-glyph': {
    call: () => {
      const glyph = (role: string | null) => renderToStaticMarkup(React.createElement(ColumnGlyph, { column: { icon: null, role } as never, size: 12 }));
      return {
        strokeWidth: Number((/stroke-width="([\d.]+)"/.exec(glyph('todo')) as RegExpExecArray)[1]),
        fallbackColor: (/background-color:([^"]+)"/.exec(glyph(null)) as RegExpExecArray)[1],
      };
    },
    inputs: [[]],
  },
  'column-dot-size': {
    call: (size: number) => Number((/height:(-?[\d.]+)(?:px)?;background/.exec(renderToStaticMarkup(
      React.createElement(ColumnGlyph, { column: { icon: null, role: null }, size }),
    )) as RegExpExecArray)[1]),
    inputs: [1, 2, 8, 10, 11, 12, 13, 14, 15, 16, 18, 20, 24, 12.75, 14.25].map((size) => [size]),
  },
};
