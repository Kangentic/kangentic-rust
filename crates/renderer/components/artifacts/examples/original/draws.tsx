/**
 * Each of the original's components by a name, with props and stores as JSON. The page beside this one and
 * `fixtures/record/markup.ts` both draw from here. `tests/shared/draws.rs` is the port's. TypeScript, because the
 * original is.
 */
import { useEffect, useState, type ComponentProps, type ReactNode } from 'react';
import { i18n as sessionI18n, type I18n } from '@lingui/core';
import { ArtifactsCardChip, ArtifactsChip } from '../../../../../../src/renderer/components/artifacts/ArtifactsChip';
import { ArtifactsField } from '../../../../../../src/renderer/components/artifacts/ArtifactsField';
import { AgentBackButton } from '../../../../../../src/renderer/components/artifacts/view/AgentBackButton';
import { ArtifactCard } from '../../../../../../src/renderer/components/artifacts/view/ArtifactCard';
import { ArtifactNoAgentRow } from '../../../../../../src/renderer/components/artifacts/view/ArtifactNoAgentRow';
import { ArtifactPublishButton, usePublishButtonState } from '../../../../../../src/renderer/components/artifacts/view/ArtifactPublishButton';
import { ArtifactToolbar } from '../../../../../../src/renderer/components/artifacts/view/ArtifactToolbar';
import { ArtifactsView } from '../../../../../../src/renderer/components/artifacts/view/ArtifactsView';
import { ArtifactsIntroCard } from '../../../../../../src/renderer/components/artifacts/view/ArtifactsIntroCard';
import { ArtifactPill, FloatingRow } from '../../../../../../src/renderer/components/artifacts/view/FloatingPill';
import { MarkNoteField } from '../../../../../../src/renderer/components/artifacts/view/MarkNoteField';
import { ZoomControl } from '../../../../../../src/renderer/components/artifacts/view/ZoomControl';
import { LanguageRestartDialog } from '../../../../../../src/renderer/components/language/LanguageRestartDialog';
import { LanguageSuggestion } from '../../../../../../src/renderer/components/language/LanguageSuggestion';
import { OverseerMascot } from '../../../../../../src/renderer/components/onboarding/OverseerMascot';
import { WalkthroughLayer } from '../../../../../../src/renderer/components/onboarding/WalkthroughLayer';
import { WelcomeChecklistDialog } from '../../../../../../src/renderer/components/onboarding/WelcomeChecklistDialog';
import { createLocaleI18n } from '../../../../../../src/renderer/i18n';
import { useAccountsStore } from '../../../../../../src/renderer/stores/accounts-store';
import { useBoardStore } from '../../../../../../src/renderer/stores/board-store';
import { useConfigStore } from '../../../../../../src/renderer/stores/config-store';
import { useLocalArtifactsStore } from '../../../../../../src/renderer/stores/local-artifacts-store';
import { useProjectStore } from '../../../../../../src/renderer/stores/project-store';
import { useSessionStore } from '../../../../../../src/renderer/stores/session-store';
import { useToastStore } from '../../../../../../src/renderer/stores/toast-store';
import type { AppLocale } from '../../../../../../src/shared/i18n/locales';
import type { LocalArtifact, Task, TaskArtifact, TaskArtifactChanges } from '../../../../../../src/shared/types';
import type { State } from '../../../../../../scripts/port-walk';
import { guestStage } from './guest';

/** The time in both pages, and in the recording. */
export const NOW = '2026-12-05T10:00:00.000Z';

/** What was asked and told since the page last wrote it down. */
export const heard: unknown[] = [];
/** Where a dropped file is on this computer, by its name. */
export const paths: Record<string, string> = {};
const tell = (name: string) => (value: unknown = null) => { heard.push(['told', [name, value]]); };

/** Puts what a walk says the stores hold in them, and leaves the rest as it is. */
export function fill(state: State) {
  if ('project' in state) useProjectStore.setState({ currentProject: state.project as never });
  if ('projects' in state) useProjectStore.setState({ projects: state.projects as never });
  Object.assign(paths, state.paths);
  if ('liveLinkEscape' in state) (window as unknown as { __mockLiveLinkEscape(id: unknown): void }).__mockLiveLinkEscape(state.liveLinkEscape);
  if ('agentList' in state) useConfigStore.setState({ agentList: state.agentList as never });
  if ('artifacts' in state) {
    useConfigStore.setState(({ config }) => {
      const next = { ...config, artifacts: state.artifacts } as typeof config;
      return { config: next, globalConfig: next };
    });
  }
  if ('hotkeyOverrides' in state) {
    useConfigStore.setState(({ globalConfig }) => ({ globalConfig: { ...globalConfig, hotkeyOverrides: state.hotkeyOverrides as never } }));
  }
  if ('permissionMode' in state) {
    useConfigStore.setState(({ config }) => ({ config: { ...config, agent: { ...config.agent, permissionMode: state.permissionMode as never } } }));
  }
  if ('onboardingBaseline' in state) {
    useConfigStore.setState(({ config }) => ({ config: { ...config, onboardingBaseline: state.onboardingBaseline as never } }));
  }
  if ('introSeen' in state) {
    useConfigStore.setState(({ config }) => ({ loading: false, config: { ...config, artifactsIntroSeen: state.introSeen as boolean } }));
  }
  for (const name of ['walkthroughStep', 'onboardingChecklistOpen', 'onboardingStepsCompleted', 'settingsOpen']) {
    if (name in state) useConfigStore.setState({ [name]: state[name] } as never);
  }
  for (const name of ['swimlanes', 'tasks', 'boardManagerOpen']) {
    if (name in state) useBoardStore.setState({ [name]: state[name] } as never);
  }
  if ('removedNames' in state) useAccountsStore.setState({ removedNames: state.removedNames as Record<string, string> });
  if ('stills' in state) {
    const stills = Object.entries(state.stills as Record<string, string | null>).map(([key, dataUrl]) => [key, { savedAt: '', dataUrl }]);
    useLocalArtifactsStore.setState((held) => ({ stills: { ...held.stills, ...Object.fromEntries(stills) } }));
  }
  if ('listed' in state) {
    const listed = { projectId: 'p1', taskId: 't1', artifacts: state.listed as LocalArtifact[] | null, failed: state.listFailed === true };
    useLocalArtifactsStore.setState({ byKey: { 'p1:t1': listed } });
  }
  for (const name of ['publishing', 'building', 'linkCopies', 'imports', 'retaking']) {
    if (name in state) useLocalArtifactsStore.setState({ [name]: state[name] } as never);
  }
  const ofSessions = [
    'sessions', 'sessionActivity', 'sessionActivityReason', 'sessionUsage', 'spawnProgress', 'sessionsHydrated', 'artifactsSelected', 'artifactsLink',
    'artifactsPlace', 'artifactsNotes', 'artifactsTyped', 'artifactsShowVersion',
  ];
  for (const name of ofSessions) if (name in state) useSessionStore.setState({ [name]: state[name] } as never);
  if ('guestAnswers' in state) guestStage()?.answers(JSON.stringify(state.guestAnswers));
  if ('guestSays' in state) guestStage()?.says(JSON.stringify(state.guestSays));
}

const stores = [useAccountsStore, useBoardStore, useConfigStore, useLocalArtifactsStore, useProjectStore, useSessionStore, useToastStore];
export function startOver() {
  for (const store of stores) {
    const { getInitialState, setState } = store as unknown as { getInitialState: () => unknown; setState: (state: unknown, replace: true) => void };
    setState(getInitialState(), true);
  }
  heard.length = 0;
  if (typeof localStorage !== 'undefined') localStorage.removeItem('kng-artifact-tool');
  for (const name of Object.keys(paths)) delete paths[name];
  guestStage()?.startOver();
}

type Props = Record<string, unknown>;

export const DRAWS: Record<string, (given: { props: Props }) => ReactNode> = {
  chip: ({ props }) => <ArtifactsChip task={props.task as Task} testId="chip" />,
  'card-chip': ({ props }) => <ArtifactsCardChip task={props.task as Task} testId="chip" />,
  field: function Shown({ props }) {
    const [changes, setChanges] = useState((props.changes ?? {}) as TaskArtifactChanges);
    return <ArtifactsField taskId="t1" artifacts={(props.artifacts ?? []) as TaskArtifact[]} changes={changes} onChange={(next) => { tell('change')({ add: next.add, remove: next.remove, rename: next.rename }); setChanges(next); }} />;
  },
  card: ({ props }) => {
    const card = { artifact: null, url: null, age: null, busy: false, ...props } as unknown as ComponentProps<typeof ArtifactCard>;
    return <ArtifactCard {...card} projectId="p1" taskId="t1" busyTestId="card-busy" onClick={() => tell('press')()} data-testid="card" />;
  },
  floating: ({ props }) => (
    <div style={{ position: 'relative', height: '80px' }}>
      <FloatingRow left={<ArtifactPill onBack={() => tell('back')()}>Pricing page</ArtifactPill>} right={props.hasRight ? 'Corner' : null} />
    </div>
  ),
  zoom: ({ props }) => {
    const { zoom, fit } = props as unknown as ComponentProps<typeof ZoomControl>;
    return <ZoomControl zoom={zoom} fit={fit} onReset={() => tell('reset')()} onFitWidth={props.hasWidth ? () => tell('width')() : undefined} onFitView={() => tell('view')()} />;
  },
  toolbar: function Shown({ props }) {
    const [tool, setTool] = useState(props.tool as ComponentProps<typeof ArtifactToolbar>['tool']);
    return <ArtifactToolbar tool={tool} onTool={(next) => { tell('tool')(next); setTool(next); }} />;
  },
  'agent-back': () => <AgentBackButton taskId="t1" onShowAgent={() => tell('agent')()} />,
  'no-agent': () => <ArtifactNoAgentRow />,
  intro: function Shown() {
    const [dismiss] = useState(() => () => tell('dismiss')());
    return <div style={{ position: 'relative', height: '560px' }}><ArtifactsIntroCard onDismiss={dismiss} /></div>;
  },
  publish: function Shown({ props }) {
    const artifact = props.artifact as LocalArtifact;
    const shown = (props.shown ?? null) as ComponentProps<typeof ArtifactPublishButton>['shown'];
    const state = usePublishButtonState('p1', 't1', artifact, shown);
    return state && <ArtifactPublishButton projectId="p1" taskId="t1" artifact={artifact} shown={shown} state={state} />;
  },
  'mark-note': function Shown({ props }) {
    const [text, setText] = useState('');
    const given = { pending: false, moving: false, focusKey: 0, ...props } as unknown as ComponentProps<typeof MarkNoteField>;
    return (
      <div style={{ position: 'relative', width: '600px', height: '400px' }}>
        <MarkNoteField
          {...given}
          text={text}
          onText={(next) => { tell('text')(next); setText(next); }}
          onSubmit={() => tell('submit')()}
          onSendAll={() => tell('send-all')()}
          onCancel={() => tell('cancel')()}
        />
      </div>
    );
  },
  /** All the big views are in this one: the overview, the open artifact with its canvas, a link that opens, and the agent. */
  view: function Shown({ props }) {
    const { height = 600, showing = true, ownsKeys = true, motion } = props as { height?: number; showing?: boolean; ownsKeys?: boolean; motion?: 'enter' | 'exit' };
    return (
      <div style={{ position: 'relative', height: `${height}px` }}>
        <ArtifactsView
          task={props.task as Task}
          projectId="p1"
          showing={showing}
          ownsKeys={ownsKeys}
          onShowAgent={() => tell('agent')()}
          motion={motion}
          onMotionEnd={() => tell('motion-end')()}
        />
      </div>
    );
  },
  mascot: ({ props }) => <OverseerMascot {...(props as unknown as ComponentProps<typeof OverseerMascot>)} />,
  'language-restart': function Shown({ props }) {
    const { locale, wordsIn } = props as { locale: AppLocale; wordsIn: AppLocale };
    const [words, setWords] = useState<I18n | null>(wordsIn === 'en' ? sessionI18n : null);
    useEffect(() => {
      if (wordsIn !== 'en') void createLocaleI18n(wordsIn).then(setWords);
    }, [wordsIn]);
    return words && <LanguageRestartDialog locale={locale} i18n={words} onConfirm={() => tell('confirm')()} onCancel={() => tell('cancel')()} />;
  },
  /** With the toasts of the app, as far as their buttons go. The real ones are another crate's. */
  'language-suggestion': function Shown() {
    const [isThere, setIsThere] = useState(true);
    const { toasts, dismissToast } = useToastStore();
    return (
      <>
        <button type="button" data-testid="leave" onClick={() => setIsThere(!isThere)}>Leave</button>
        {isThere && <LanguageSuggestion />}
        {toasts.map((toast) => (
          <p key={toast.id}>
            <button type="button" data-testid="toast-action" onClick={() => toast.action?.onClick()}>{toast.action?.label ?? 'No button'}</button>
            <button type="button" data-testid="toast-close" onClick={() => { toast.onDismiss?.(); dismissToast(toast.id); }}>Close</button>
          </p>
        ))}
      </>
    );
  },
  /** Shown while the store says it is open, as the app does it. */
  welcome: function Shown() {
    return useConfigStore((state) => state.onboardingChecklistOpen) && <WelcomeChecklistDialog />;
  },
  /** The hint over a made-up board, with a box in place of each screen a step opens. */
  walkthrough: function Shown() {
    const [isDragging, setIsDragging] = useState(false);
    const settingsOpen = useConfigStore((state) => state.settingsOpen);
    const { swimlanes, tasks, boardManagerOpen, newTaskRequestNonce, newTaskDismissNonce } = useBoardStore();
    return (
      <>
        <div style={{ display: 'flex', gap: '20px' }}>
          {swimlanes.map((lane) => (
            <div key={lane.id} data-swimlane-id={lane.id} style={{ width: '140px', height: '220px' }}>
              {lane.name}
              {tasks.filter((task) => task.swimlane_id === lane.id).map((task) => <div key={task.id} data-task-id={task.id} style={{ height: '40px' }}>{task.title}</div>)}
            </div>
          ))}
        </div>
        <button type="button" data-testid="swimlane-add-task">Add task</button>
        <button type="button" data-testid="drag" onClick={() => setIsDragging(!isDragging)}>Drag</button>
        {isDragging && <div className="drag-overlay">A card</div>}
        {settingsOpen && <div data-testid="settings-panel" style={{ position: 'fixed', left: '64px', top: '40px', width: '500px', height: '500px' }} />}
        {(boardManagerOpen || newTaskRequestNonce > newTaskDismissNonce) && (
          <div data-dismissable-layer="true"><div style={{ position: 'fixed', left: '340px', top: '100px', width: '320px', height: '300px' }} /></div>
        )}
        <WalkthroughLayer />
      </>
    );
  },
};
