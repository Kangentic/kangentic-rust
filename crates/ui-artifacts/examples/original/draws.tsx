/**
 * Each of the original's components by a name, with props and stores as JSON. The page beside this one and
 * `fixtures/record/markup.ts` both draw from here. `tests/shared/draws.rs` is the port's. TypeScript, because the
 * original is.
 */
import { useState, type ComponentProps, type ReactNode } from 'react';
import { ArtifactsCardChip, ArtifactsChip } from '../../../../src/renderer/components/artifacts/ArtifactsChip';
import { ArtifactsField } from '../../../../src/renderer/components/artifacts/ArtifactsField';
import { AgentBackButton } from '../../../../src/renderer/components/artifacts/view/AgentBackButton';
import { ArtifactCard } from '../../../../src/renderer/components/artifacts/view/ArtifactCard';
import { ArtifactNoAgentRow } from '../../../../src/renderer/components/artifacts/view/ArtifactNoAgentRow';
import { ArtifactPublishButton, usePublishButtonState } from '../../../../src/renderer/components/artifacts/view/ArtifactPublishButton';
import { ArtifactToolbar } from '../../../../src/renderer/components/artifacts/view/ArtifactToolbar';
import { ArtifactsIntroCard } from '../../../../src/renderer/components/artifacts/view/ArtifactsIntroCard';
import { ArtifactPill, FloatingRow } from '../../../../src/renderer/components/artifacts/view/FloatingPill';
import { MarkNoteField } from '../../../../src/renderer/components/artifacts/view/MarkNoteField';
import { ZoomControl } from '../../../../src/renderer/components/artifacts/view/ZoomControl';
import { useAccountsStore } from '../../../../src/renderer/stores/accounts-store';
import { useConfigStore } from '../../../../src/renderer/stores/config-store';
import { useLocalArtifactsStore } from '../../../../src/renderer/stores/local-artifacts-store';
import { useProjectStore } from '../../../../src/renderer/stores/project-store';
import { useSessionStore } from '../../../../src/renderer/stores/session-store';
import { useToastStore } from '../../../../src/renderer/stores/toast-store';
import type { LocalArtifact, Task, TaskArtifact, TaskArtifactChanges } from '../../../../src/shared/types';
import type { State } from '../../../../scripts/port-walk';

/** The time in both pages, and in the recording. */
export const NOW = '2026-12-05T10:00:00.000Z';

/** What was asked and told since the page last wrote it down. */
export const heard: unknown[] = [];
const tell = (name: string) => (value: unknown = null) => { heard.push(['told', [name, value]]); };

/** Puts what a walk says the stores hold in them, and leaves the rest as it is. */
export function fill(state: State) {
  if ('project' in state) useProjectStore.setState({ currentProject: state.project as never });
  if ('agentList' in state) useConfigStore.setState({ agentList: state.agentList as never });
  if ('artifacts' in state) {
    useConfigStore.setState(({ config }) => {
      const next = { ...config, artifacts: state.artifacts } as typeof config;
      return { config: next, globalConfig: next };
    });
  }
  if ('removedNames' in state) useAccountsStore.setState({ removedNames: state.removedNames as Record<string, string> });
  if ('stills' in state) {
    const stills = Object.entries(state.stills as Record<string, string | null>).map(([key, dataUrl]) => [key, { savedAt: '', dataUrl }]);
    useLocalArtifactsStore.setState((held) => ({ stills: { ...held.stills, ...Object.fromEntries(stills) } }));
  }
  if ('publishing' in state) useLocalArtifactsStore.setState({ publishing: state.publishing as Record<string, number> });
  for (const name of ['sessions', 'sessionActivity', 'sessionActivityReason']) {
    if (name in state) useSessionStore.setState({ [name]: state[name] } as never);
  }
}

const stores = [useAccountsStore, useConfigStore, useLocalArtifactsStore, useProjectStore, useSessionStore, useToastStore];
export function startOver() {
  for (const store of stores) {
    const { getInitialState, setState } = store as unknown as { getInitialState: () => unknown; setState: (state: unknown, replace: true) => void };
    setState(getInitialState(), true);
  }
  heard.length = 0;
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
};
