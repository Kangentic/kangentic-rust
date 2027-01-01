// What the originals draw with the same props, and what their plain functions answer. tests/markup.rs draws
// the same cases, by the same names.
//
// The components with texts are not here. They were compared in the browser, before the recorder could draw them.
import { Inbox } from 'lucide-react';
import { createElement as h } from 'react';
import type { FunctionComponent, ReactElement, ReactNode } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { AGENT_MARKS } from '../../../../../src/renderer/components/agent-marks';
import { ARTIFACT_PLATFORM_MARKS } from '../../../../../src/renderer/components/artifact-platform-marks';
import { PriorityMeter, priorityMeterBars, priorityMeterWidth, snapToDevicePixels } from '../../../../../src/renderer/components/backlog/PriorityMeter';
import { ButtonGroup } from '../../../../../src/renderer/components/ButtonGroup';
import { CenteredSpinner } from '../../../../../src/renderer/components/CenteredSpinner';
import { CountBadge } from '../../../../../src/renderer/components/CountBadge';
import { DisclosureSection } from '../../../../../src/renderer/components/DisclosureSection';
import { ExternalLinkButton } from '../../../../../src/renderer/components/ExternalLinkButton';
import { Field } from '../../../../../src/renderer/components/Field';
import { HeaderActionButton } from '../../../../../src/renderer/components/HeaderActionButton';
import { describeConfigHost, matchingConfigHosts } from '../../../../../src/renderer/components/host-address';
import { IconBadge } from '../../../../../src/renderer/components/IconBadge';
import { IconSlot } from '../../../../../src/renderer/components/IconSlot';
import { Pill } from '../../../../../src/renderer/components/Pill';
import { SegmentedControl } from '../../../../../src/renderer/components/SegmentedControl';
import { SettingText } from '../../../../../src/renderer/components/SettingText';
import { StackChevron } from '../../../../../src/renderer/components/StackChevron';
import { Tabs } from '../../../../../src/renderer/components/Tabs';
import { ToggleCard, ToggleIndicator } from '../../../../../src/renderer/components/ToggleCard';
import { AgentLogo, ArtifactPlatformLogo } from '../../../../../src/renderer/components/VendorMark';
import { chunkLoadError } from './record/chunk-load-error';
import markdownEditing from './record/markdown-editing';
import { contextMenuPlacement } from './record/context-menu-placement';
import { markdownInputs, markdownMarkup, markdownNodes, markupInputs, urlInputs, urlTransform } from './record/markdown';
import { qrInputs, qrPixels } from './record/qr';
import { virtualInputs, virtualRows } from './record/virtual-rows';
// Its inputs come from a row of random numbers that other recordings there share. Last, because it makes a page.
import { tabFocusEntry } from '../../../utils/text/fixtures/record/screen-state';

const ENTITIES: Record<string, string> = { '&quot;': '"', '&#x27;': "'", '&lt;': '<', '&gt;': '>', '&amp;': '&' };
const plain = (text: string) => text.replace(/&(quot|#x27|lt|gt|amp);/g, (entity) => ENTITIES[entity]);

/** The markup as a list of tags and texts. The order of attributes and extra spaces in a class say nothing. */
const pieces = (html: string): string[] => (html.match(/<[^>]*>|[^<]+/g) ?? []).flatMap((piece) => {
  if (!piece.startsWith('<')) return [plain(piece)];
  if (/^<\/(path|rect|circle|line|polyline|polygon|ellipse|input|img|br|col)>$/.test(piece)) return [];
  const name = /^<\/?[\w-]+/.exec(piece)?.[0] ?? '';
  const attributes = [...piece.matchAll(/([\w:-]+)="([^"]*)"/g)]
    .map(([, key, value]) => `${key}=${key === 'class' ? plain(value).split(/\s+/).filter(Boolean).join(' ') : plain(value)}`)
    .sort();
  return [[name, ...attributes].join(' | ')];
});

// `createElement` cannot tell which value a generic component is for.
const generic = <Props>(component: unknown) => component as FunctionComponent<Props>;
const nothing = () => {};
const icon = h(Inbox, { size: 14 });
const badge = h(CountBadge, { count: 7 });

const pills = ['icon', 'xs', 'sm', 'md', 'lg', 'card'] as const;
const badges = ['problems', 'ready', 'uncommitted', 'unpushed', 'running', 'idle', 'attention'] as const;
const views = [{ value: 'board', label: 'Board', icon, testId: 'view-board', tip: 'The columns' }, { value: 'backlog', label: 'Backlog', ariaLabel: 'Backlog, 7', trailing: badge }, { value: 'off', label: 'Off', disabled: true, disabledReason: 'Not now' }];
const tabs = [{ id: 'one', label: 'One', icon }, { id: 'two', label: 'Two', badge }, { id: 'three', label: 'Three' }];
const segmented = (props: object) => h(generic<object>(SegmentedControl), { options: views, value: 'backlog', onChange: nothing, ...props });
const tabRow = (props: object) => h(generic<object>(Tabs), { tabs, selectedId: 'two', onSelect: nothing, ariaLabel: 'Places', idPrefix: 'places', ...props });

const markup: Record<string, () => ReactElement> = {
  ...Object.fromEntries(pills.map((size) => [`pill ${size}`, () => h(Pill, { size, 'data-testid': 'pill' } as object, 'Text "here" & there')])),
  'pill square button': () => h(Pill, { shape: 'square', justify: 'start', onClick: nothing, className: 'extra' } as object, icon, 'Go'),
  'pill disabled': () => h(Pill, { onClick: nothing, disabled: true } as object, 'Go'),
  'pill texts': () => h(Pill, {} as object, 'Go ', 'on', icon, 'now'),
  'pill div': () => h(Pill, { as: 'div' } as object, 'Go'),
  'count': () => h(CountBadge, { count: 21 }),
  'count solid': () => h(CountBadge, { count: 3, variant: 'solid', size: 'xs', className: 'ml-1', testId: 'count' }),
  'count danger': () => h(CountBadge, { count: 12, variant: 'solid', size: 'pill', tone: 'danger' }),
  ...Object.fromEntries(badges.flatMap((kind) => [
    [`badge ${kind}`, () => h(IconBadge, { kind, testId: 'badge' })],
    [`badge tip ${kind}`, () => h(IconBadge, { kind, placement: 'tip' })],
  ])),
  'button group': () => h(generic<object>(ButtonGroup), { options: [{ value: 'a', label: 'A' }, { value: 'b', label: 'B' }], value: 'b', onChange: nothing, label: 'Group by', icon }),
  'button group small': () => h(generic<object>(ButtonGroup), { options: [{ value: 'a', label: 'A' }], value: 'b', onChange: nothing, size: 'sm', ariaLabel: 'Letters', label: 'Group by' }),
  'segmented': () => segmented({}),
  'segmented raised': () => segmented({ ground: 'raised', tight: true, ariaLabel: 'View', testId: 'view', className: 'mt-1' }),
  'segmented quiet': () => segmented({ quiet: true, fullWidth: true, labelClassName: 'hidden' }),
  'segmented off': () => segmented({ disabled: true, optionSpacingClassName: 'px-2 gap-1' }),
  'tabs': () => tabRow({ testId: 'tabs', trailing: 'End' }),
  'tabs fit': () => tabRow({ fit: 'icons-then-scroll', selectedId: 'one' }),
  'setting text': () => h(SettingText, { label: 'Name', description: 'What it is', labelTrailing: icon, className: 'flex-1' }),
  'setting text bare': () => h(SettingText, { label: 'Name' }),
  'toggle': () => h(ToggleCard, { label: 'Sound', description: 'Plays one', checked: true, onChange: nothing, icon, info: 'Longer', testId: 'sound' }),
  'toggle off': () => h(ToggleCard, { label: 'Sound', description: 'Plays one', checked: false, onChange: nothing, ariaLabel: 'Play a sound', disabled: true }),
  'toggle indicator': () => h(ToggleIndicator, { checked: true, className: 'ml-2' }),
  'disclosure': () => h(DisclosureSection, { title: 'Advanced', testId: 'advanced', children: 'Inside' }),
  'disclosure open': () => h(DisclosureSection, { title: 'Advanced', testId: 'advanced', open: true, disabled: true, children: 'Inside' }),
  'external link': () => h(ExternalLinkButton, { label: 'Docs', url: 'https://example.com', testId: 'docs' }),
  'external link wide': () => h(ExternalLinkButton, { label: 'Docs', url: 'https://example.com', fullWidth: true }),
  'field hint': () => h(Field, { label: 'Name', hint: 'Short', className: 'mt-2', children: 'control' } as Parameters<typeof Field>[0]),
  'field error': () => h(Field, { label: 'Name', hint: 'Short', error: 'Too long', children: 'control' } as Parameters<typeof Field>[0]),
  'header button': () => h(HeaderActionButton, { icon: Inbox, onClick: nothing, tip: 'Open the inbox', testId: 'inbox' } as Parameters<typeof HeaderActionButton>[0]),
  'header button active': () => h(HeaderActionButton, { icon: Inbox, onClick: nothing, tip: 'Open the inbox', label: 'Inbox', active: true, expanded: false } as Parameters<typeof HeaderActionButton>[0]),
  'header button small': () => h(HeaderActionButton, { icon: Inbox, onClick: nothing, tip: 'Open', ariaLabel: 'Inbox', size: 'small', disabled: true, disabledReason: 'Empty', className: 'ml-1' } as Parameters<typeof HeaderActionButton>[0]),
  'icon slot': () => h(IconSlot, { size: 18, className: 'shrink-0', children: icon }),
  'icon slot grow': () => h(IconSlot, { size: 18, grow: true, children: badge }),
  'spinner': () => h(CenteredSpinner, { testId: 'wait' }),
  'stack chevron': () => h(StackChevron),
  'meter': () => h(PriorityMeter, { level: 2, levelCount: 5, color: '#f59e0b' }),
  'meter none': () => h(PriorityMeter, { level: 0, levelCount: 3, color: 'red' }),
  ...Object.fromEntries([...Object.keys(AGENT_MARKS), 'unknown'].map((agent) => [`agent ${agent}`, () => h(AgentLogo, { agent, label: 'An agent' })])),
  ...Object.fromEntries([...Object.keys(ARTIFACT_PLATFORM_MARKS), 'unknown'].map((platformId) => [`platform ${platformId}`, () => h(ArtifactPlatformLogo, { platformId, size: 12 })])),
  ...Object.fromEntries(['claude', 'unknown'].map((agent) => [`bare agent ${agent}`, () => h(AgentLogo, { agent })])),
  ...Object.fromEntries([Object.keys(ARTIFACT_PLATFORM_MARKS)[0], 'unknown'].map((platformId) => [`named platform ${platformId}`, () => h(ArtifactPlatformLogo, { platformId, label: 'A platform' })])),
};

const levels = [1, 2, 3, 4, 5, 6, 7, 8];
const ratios = [1, 1.25, 1.5, 1.75, 2, 2.5, 3];
const hosts = [
  { alias: 'build-box', hostName: 'build.example.com', user: 'dev' },
  { alias: 'Build-Staging', hostName: null, user: null },
  { alias: 'gpu-rig', hostName: 'gpu.example.com', user: null },
  { alias: 'a', hostName: null, user: 'ops' },
  { alias: 'ops-box', hostName: null, user: 'ops' },
  ...Array.from({ length: 12 }, (_, index) => ({ alias: `node-${index}`, hostName: null, user: null })),
];

export default {
  ...contextMenuPlacement,
  ...chunkLoadError,
  markup: {
    call: (name: string) => pieces(renderToStaticMarkup(markup[name]() as ReactNode)),
    inputs: Object.keys(markup).map((name): [string] => [name]),
  },
  'meter-bars': {
    call: priorityMeterBars,
    inputs: levels.flatMap((count) => [-1, 0, 1, 2, 3, 9].map((level): [number, number] => [level, count])),
  },
  'meter-width': {
    call: priorityMeterWidth,
    inputs: levels.flatMap((count) => ratios.map((ratio): [number, number] => [count, ratio])),
  },
  'device-pixels': {
    call: snapToDevicePixels,
    inputs: [1, 2, 3, 10].flatMap((length) => ratios.map((ratio): [number, number] => [length, ratio])),
  },
  'config-hosts': {
    call: (typed: string) => matchingConfigHosts(hosts, typed).map((host) => [host.alias, describeConfigHost(host)]),
    inputs: ['', '  ', 'build', ' Build ', 'RIG', 'gpu-rig', 'GPU-RIG', 'node', 'a', 'ops', 'dev@build.example.test'].map((typed): [string] => [typed]),
  },
  'markdown-nodes': { call: markdownNodes, inputs: markdownInputs },
  'markdown-markup': { call: (content: string, isDocument: boolean) => pieces(markdownMarkup(content, isDocument)), inputs: markupInputs },
  'url-transform': { call: urlTransform, inputs: urlInputs },
  'qr-pixels': { call: qrPixels, inputs: qrInputs },
  'virtual-rows': { call: virtualRows, inputs: virtualInputs },
  ...markdownEditing,
  ...tabFocusEntry,
};
