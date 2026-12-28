// How a window starts. `index.tsx` starts as it is imported, so each scene imports a copy of its own: the bundler takes
// one file under two endings for two modules.
import client from 'react-dom/client';
import type { ReactElement } from 'react';
import { i18n } from '@lingui/core';
import { endings, replaceGlobals } from '../../../hooks/fixtures/record/page';
// @ts-ignore -- only the stand-in has it
import { loadsWith } from '../../../../../src/renderer/i18n/catalogs';
import { App } from '../../../../../src/renderer/App';
import { ErrorBoundary } from '../../../../../src/renderer/components/ErrorBoundary';
import { PopOutSurfaceRoot, PopOutWarmShell } from '../../../../../src/renderer/pop-out/PopOutSurfaceRoot';

interface Start {
  /** Missing: the preload says no language. */
  locale?: string;
  /** What loading the catalog fails with. */
  fails?: string;
  hasIcon?: boolean;
  descriptor?: unknown;
  warmKind?: string;
  hash?: string;
  /** What promises fail with afterwards. A text in a list is thrown as it is. */
  reasons?: Array<string | [string]>;
}

/* eslint-disable @typescript-eslint/ban-ts-comment */
const copies: Array<() => Promise<unknown>> = [
  // @ts-ignore -- the ending is the bundler's
  () => import('../../../../../src/renderer/index.tsx?1'),
  // @ts-ignore
  () => import('../../../../../src/renderer/index.tsx?2'),
  // @ts-ignore
  () => import('../../../../../src/renderer/index.tsx?3'),
  // @ts-ignore
  () => import('../../../../../src/renderer/index.tsx?4'),
  // @ts-ignore
  () => import('../../../../../src/renderer/index.tsx?5'),
  // @ts-ignore
  () => import('../../../../../src/renderer/index.tsx?6'),
  // @ts-ignore
  () => import('../../../../../src/renderer/index.tsx?7'),
  // @ts-ignore
  () => import('../../../../../src/renderer/index.tsx?8'),
];

const roots = new Map<unknown, string>([[App, 'main'], [PopOutSurfaceRoot, 'popOut'], [PopOutWarmShell, 'warm']]);

/** The root below the parts that every window has. */
function rootOf(element: ReactElement<{ children: ReactElement }>): unknown[] {
  const isBoundary = element.type === ErrorBoundary;
  const child = element.props.children as ReactElement<{ children: ReactElement }>;
  if (!isBoundary) return rootOf(child);
  const name = roots.get(child.type);
  if (!name) throw new Error('a root that no scene knows');
  return [name, child.props];
}

async function starts(start: Start): Promise<unknown[]> {
  const copy = copies.shift();
  if (!copy) throw new Error('write one more copy of index.tsx');
  const log: unknown[] = [];
  let hears: (event: { reason: unknown }) => void = () => undefined;
  const { createRoot } = client;
  const realError = console.error;
  const root = {
    set lang(code: string) { log.push(['lang', code]); },
  };
  replaceGlobals({
    location: { hash: start.hash ?? '' },
    addEventListener: (name: string, listener: typeof hears) => { log.push(['listens', name]); hears = listener; },
    document: {
      querySelector: (selector: string) => (selector === 'link[rel="icon"]' && start.hasIcon ? {} : null),
      createElement: (tag: string) => ({ tag }),
      head: { appendChild: ({ tag, rel, type }: Record<string, string>) => { log.push(['icon', tag, rel, type]); } },
      getElementById: () => null,
      documentElement: root,
    },
    electronAPI: {
      analytics: { trackRendererError: (message: string, context: unknown) => { log.push(['tells', message, context]); } },
      popOut: { getDescriptor: () => start.descriptor ?? null, warmKind: start.warmKind ?? null },
      ...(start.locale === undefined ? {} : { language: { getBootLocale: () => start.locale } }),
    },
  });
  loadsWith(async (locale: string) => {
    log.push(['catalog', locale]);
    if (start.fails) throw new Error(start.fails);
  });
  client.createRoot = (() => ({ render: (element: ReactElement<{ children: ReactElement }>) => { log.push(['draws', ...rootOf(element)]); } })) as never;
  console.error = (text: unknown) => { log.push(['logs', text]); };
  try {
    await copy();
    await new Promise((resolve) => { setImmediate(resolve); });
    for (const reason of start.reasons ?? []) hears({ reason: typeof reason === 'string' ? new Error(reason) : reason[0] });
    return log;
  } finally {
    client.createRoot = createRoot;
    console.error = realError;
    i18n.activate('en');
    for (const end of endings.splice(0)) end();
  }
}

const stats = { kind: 'stats', params: {} };
const windows: Start[] = [
  { locale: 'en', reasons: ['No such task (kangentic:reported)', 'No such task', ['a text (kangentic:reported)'], ''] },
  { locale: 'de' },
  { locale: 'zh-CN', fails: 'gone', hasIcon: true },
  { hasIcon: true, warmKind: 'no such kind' },
  { locale: 'ja', descriptor: stats },
  { locale: 'en', warmKind: 'changes' },
  { locale: 'en', descriptor: stats, warmKind: 'changes' },
  { locale: 'en', hash: '#stats' },
];

export default { 'window-start': { call: starts, inputs: windows.map((start): [Start] => [start]) } };
