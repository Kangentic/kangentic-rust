/**
 * The original's diff viewer by itself, with monaco in it. TypeScript, because the original is.
 * `npx vite --port 7366 --strictPort` serves it at `/crates/libraries/diff-editor/examples/original/index.html`, and
 * `?theme=light` shows another theme. `window.showDiff({ ... })` changes what it shows, and `window.__monaco` is monaco.
 */
import { useState } from 'react';
import { createRoot } from 'react-dom/client';
import { flushSync } from 'react-dom';
import { i18n } from '@lingui/core';
import { I18nProvider } from '@lingui/react';
import '../../../../../src/renderer/index.css';
import '../../../../../src/renderer/monacoConfig';
import { DiffViewer } from '../../../../../src/renderer/components/dialogs/task-detail/changes/DiffViewer';
import { activateLocale } from '../../../../../src/renderer/i18n';
import { useConfigStore } from '../../../../../src/renderer/stores/config-store';
import type { AppConfig, ThemeMode } from '../../../../../src/shared/types';

interface Shown {
  original: string;
  modified: string;
  language: string;
  filePath: string;
  viewMode: 'split' | 'inline';
  width: number;
  height: number;
  config: Partial<AppConfig>;
  comments: boolean;
}

const theme = (new URLSearchParams(location.search).get('theme') ?? 'night') as ThemeMode;

function Page() {
  const [shown, setShown] = useState<Shown>({
    original: '', modified: '', language: 'typescript', filePath: 'src/sample.ts', viewMode: 'split', width: 1000, height: 600, config: {}, comments: false,
  });
  Object.assign(window, {
    showDiff: (next: Partial<Shown>) => {
      const config = { theme, ...next.config } as Partial<AppConfig>;
      useConfigStore.setState((state) => ({ config: { ...state.config, ...config }, globalConfig: { ...state.globalConfig, ...config } }));
      flushSync(() => setShown((before) => ({ ...before, ...next })));
    },
  });
  return (
    <main data-walk="true" style={{ width: `${shown.width}px`, height: `${shown.height}px` }}>
      <DiffViewer
        original={shown.original}
        modified={shown.modified}
        language={shown.language}
        image={null}
        filePath={shown.filePath}
        contentFilePath={shown.filePath}
        scrollKey="page"
        status="M"
        viewMode={shown.viewMode}
        onViewModeChange={(viewMode) => setShown((before) => ({ ...before, viewMode }))}
        binary={false}
        isFocused
        projectPath="/mock/project"
        lineComments={shown.comments ? ({ onSubmit: () => {} } as never) : null}
      />
    </main>
  );
}

document.documentElement.className = `theme-${theme}`;
await activateLocale('en');
createRoot(document.getElementById('root')!).render(<I18nProvider i18n={i18n}><Page /></I18nProvider>);
