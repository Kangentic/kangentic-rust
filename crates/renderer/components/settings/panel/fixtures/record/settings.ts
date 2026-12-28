import type { Project } from '../../../../../../../src/shared/types';
import { MCP_SERVER_DOCS_URL, MCP_TOOL_CATEGORIES, MCP_TOOL_MANIFEST, mcpToolDocsUrl } from '../../../../../../../src/renderer/components/settings/mcp-tool-manifest';
import { copyName } from '../../../../../../../src/renderer/components/settings/saved-item-copy-name';
import { PROJECT_TAB_GLOBALS, SETTINGS_REGISTRY, TAB_LABELS, settingProps } from '../../../../../../../src/renderer/components/settings/settings-registry';
import { computeSearchResults } from '../../../../../../../src/renderer/components/settings/settings-search';
import { SETTINGS_TABS, TIER_LABELS } from '../../../../../../../src/renderer/components/settings/settings-tabs';
import { resolveSettingsProject } from '../../../../../../../src/renderer/components/settings/settings-target-project';
import { splitPathList } from '../../../../../../../src/renderer/components/settings/split-path-list';
import { translateText } from '../../../../../../../src/renderer/i18n/translate';

const queries = [
  '', '   ', '.,!?', '"\' ;:', 'shortcut', 'hotkey', 'keybind', 'keyboard', 'get the app', 'kangentic relay', 'official', 'kangentic cloud',
  'cloud', 'Push to talk.', 'push to talk', 'release, buffer', 'release buffer?', '"release buffer"!', 'release: buffer;', 'release buffer',
  'kangentic.json', 'side-by-side', 'node_modules', '100%', "agent's", 'e.g', 'THEME', 'graphite', 'peach', 'minutes', 'every 5 minutes',
  'agent model', 'agent  model', 'agent\tmodel\nclaude', 'model model', 'advanced', 'dictation', 'privacy', 'eval', 'inspection', 'zebra', 'é', '🎉',
  '\ufeffagent\u00a0model', '\u0085agent', 'İ', 'a', 'account switching order', 'links',
];

const project = (id: string, path: string) => ({ id, name: id, path } as Project);
const [one, two] = [project('one', '/repo/one'), project('two', '/repo/two')];
const oneInTheList = { ...one, name: 'One in the list' };

const long = 'Review the board and say what is stuck, what is waiting for a person, and what can go on';

export const settings = {
  'setting-tabs': {
    call: () => SETTINGS_TABS.map(({ id, label, category, tier }) => [id, translateText(label), category, tier ?? null, translateText(TAB_LABELS[id])]),
    inputs: [[]],
  },
  'setting-tiers': {
    call: () => Object.entries(TIER_LABELS).map(([tier, label]) => [tier, translateText(label)]),
    inputs: [[]],
  },
  'setting-registry': {
    call: () => SETTINGS_REGISTRY.map(({ id, tabId, scope, section, keywords }) => [id, tabId, scope, section ? translateText(section) : null, keywords ?? [], settingProps(id)]),
    inputs: [[]],
  },
  'project-tab-globals': { call: () => Object.entries(PROJECT_TAB_GLOBALS), inputs: [[]] },
  'setting-search': {
    call: (query: string) => {
      const { matchingIds, tabMatchCounts } = computeSearchResults(query, SETTINGS_REGISTRY);
      return [[...matchingIds].sort(), [...tabMatchCounts].map(([tab, count]) => [tab, count])];
    },
    inputs: queries.map((query): [string] => [query]),
  },
  'mcp-tools': {
    call: () => [
      MCP_SERVER_DOCS_URL,
      MCP_TOOL_CATEGORIES.map(({ id, label, startsClosed }) => [id, translateText(label), startsClosed ?? false]),
      MCP_TOOL_MANIFEST.map(({ name, label, blurb, category }) => [name, label, blurb, category, mcpToolDocsUrl(name)]),
    ],
    inputs: [[]],
  },
  'settings-project': {
    call: (projectSettingsPath: string | null, currentProject: Project | null, projects: Project[]) =>
      resolveSettingsProject({ projectSettingsPath, currentProject, projects })?.name ?? null,
    inputs: [
      [null, null, []], [null, null, [one]], [null, one, [oneInTheList, two]], ['', one, [two]], ['', null, [one]], ['/repo/two', one, [oneInTheList, two]],
      ['/repo/gone', one, [oneInTheList, two]], ['/repo/one', one, [oneInTheList, two]], ['/repo/one', one, []], ['/repo/one', null, []],
      ['/repo/one', null, [oneInTheList]], ['/REPO/one', null, [one]], [null, project('empty', ''), [project('listed', '')]],
    ] as [string | null, Project | null, Project[]][],
  },
  'path-list': {
    call: splitPathList,
    inputs: [
      '', ' ', ',', ',,', '.env', ' .env , .env.local,,config/', '*.{js,ts}, a', '{a,{b,c},d},e', '}a,b', 'a},b', '{a,b', '{{a},b},c', '\ufeff a \u00a0,\u0085b', 'été,🎉', 'a\nb,\tc',
    ].map((text): [string] => [text]),
  },
  'copy-name': {
    call: copyName,
    inputs: [
      ['Review', [], 'copy'], ['Review', ['Review copy'], 'copy'], ['Review', ['Review copy', 'Review copy 2', 'Review copy 3'], 'copy'],
      ['Review', [' review COPY ', 'REVIEW copy 2'], 'copy'], ['Review', ['Review copy'], 'Kopie'], ['Review', ['Review copy 2'], 'copy'],
      [long, [], 'copy'], [long, [`${long.slice(0, 75)} copy`], 'copy'], [`${'a'.repeat(74)} bcd`, [], 'copy'], ['', [], 'copy'], ['', [' copy'], 'copy'],
      ['  Review  ', [], 'copy'], ['x', [], 'y'.repeat(90)], ['ÉTÉ', ['été copy'], 'copy'], ['🎉'.repeat(37), [], 'copy'],
    ] as [string, string[], string][],
  },
};
