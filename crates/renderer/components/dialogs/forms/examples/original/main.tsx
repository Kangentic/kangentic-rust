/**
 * The original's dialogs, on the stage that `walk.ts` plays on. `../pages/stage.rs` is the port's. TypeScript, because
 * the original is. `npx vite --port 7364 --strictPort` serves it at `/crates/renderer/components/dialogs/forms/examples/original/index.html`, and
 * `?theme=light` shows another theme.
 */
import { useRef, useState, type ComponentProps, type ReactNode } from 'react';
import { createRoot } from 'react-dom/client';
import { flushSync } from 'react-dom';
import { i18n } from '@lingui/core';
import { I18nProvider } from '@lingui/react';
import { Globe } from 'lucide-react';
import '../../../../../../../src/renderer/index.css';
import { AddProjectDialogs } from '../../../../../../../src/renderer/components/dialogs/AddProjectDialogs';
import { AdvancedOverridesSection } from '../../../../../../../src/renderer/components/dialogs/AdvancedOverridesSection';
import { BranchPicker } from '../../../../../../../src/renderer/components/dialogs/BranchPicker';
import { Combobox } from '../../../../../../../src/renderer/components/dialogs/Combobox';
import { DescriptionLimitNote } from '../../../../../../../src/renderer/components/dialogs/DescriptionLimitNote';
import { FontCombobox } from '../../../../../../../src/renderer/components/dialogs/FontCombobox';
import { IconPickerDialog } from '../../../../../../../src/renderer/components/dialogs/IconPickerDialog';
import { LeftoverProcessesDialog } from '../../../../../../../src/renderer/components/dialogs/LeftoverProcessesDialog';
import { ModelCombobox } from '../../../../../../../src/renderer/components/dialogs/ModelCombobox';
import { NewTaskDialog } from '../../../../../../../src/renderer/components/dialogs/NewTaskDialog';
import { ProjectPathMissingDialog } from '../../../../../../../src/renderer/components/dialogs/ProjectPathMissingDialog';
import { TaskBranchRow } from '../../../../../../../src/renderer/components/dialogs/TaskBranchRow';
import { TaskChangesDialog } from '../../../../../../../src/renderer/components/dialogs/TaskChangesDialog';
import { WorktreePlacementControl } from '../../../../../../../src/renderer/components/dialogs/WorktreePlacementControl';
import { activateLocale } from '../../../../../../../src/renderer/i18n';
import { useBoardStore } from '../../../../../../../src/renderer/stores/board-store';
import { useConfigStore } from '../../../../../../../src/renderer/stores/config-store';
import { useLeftoverProcessesStore } from '../../../../../../../src/renderer/stores/leftover-processes-store';
import { useProjectStore } from '../../../../../../../src/renderer/stores/project-store';
import { useSessionStore } from '../../../../../../../src/renderer/stores/session-store';
import { useSshStore } from '../../../../../../../src/renderer/stores/ssh-store';
import { useToastStore } from '../../../../../../../src/renderer/stores/toast-store';
import { useWorkflowStore } from '../../../../../../../src/renderer/stores/workflow-store';
import { invalidateGitBranchesCache } from '../../../../../../../src/renderer/utils/git-branches';
import { invalidateProjectProbeCache } from '../../../../../../../src/renderer/utils/project-probe';
import { resetRendererFailureReports, setRendererFailureSink } from '../../../../../../../src/renderer/utils/renderer-failure';
import type { LeftoverProcessReport, TaskRunMode } from '../../../../../../../src/shared/types';
import type { Answers, Stage, State, Walk } from './walk';

/** The time in both pages. */
const NOW = Date.parse('2026-11-02T09:05:00.000Z');
Date.now = () => NOW;

let heard: unknown[] = [];
let answers: Answers = {};
let setOpen: (isOpen: boolean) => void = () => {};
const tell = (name: string) => (value: unknown = null) => { heard.push(['told', [name, value]]); };

/** Main says only what a walk makes it say, and what it is asked is written down. */
function holdMain() {
  const api = window.electronAPI as unknown as Record<string, Record<string, unknown>>;
  const areas = ['agents', 'app', 'automations', 'boardConfig', 'config', 'dialog', 'git', 'leftoverProcesses', 'projectGroups', 'projects', 'ssh', 'swimlanes', 'tasks'];
  for (const area of areas) {
    for (const [method, does] of Object.entries(api[area] ?? {})) {
      if (typeof does !== 'function' || method.startsWith('on')) continue;
      const name = `${area}.${method}`;
      api[area][method] = (...given: unknown[]) => {
        heard.push([name, given]);
        const answer = answers[name];
        if (!answer) return new Promise(() => {});
        const says = () => ('error' in answer ? Promise.reject(new Error(answer.error)) : Promise.resolve(structuredClone(answer.ok)));
        return answer.after ? new Promise((resolve) => { setTimeout(resolve, answer.after); }).then(says) : says();
      };
    }
  }
}

function fill(state: State) {
  const has = (name: keyof State) => name in state;
  if (has('project')) useProjectStore.setState({ currentProject: state.project as never });
  if (has('projects')) useProjectStore.setState({ projects: state.projects as never });
  if (has('groups')) useProjectStore.setState({ groups: state.groups as never });
  if (has('missingPathProject')) useProjectStore.setState({ missingPathProject: state.missingPathProject as never });
  if (has('swimlanes')) useBoardStore.setState({ swimlanes: state.swimlanes as never });
  if (has('boardProfiles')) useBoardStore.setState({ boardProfiles: state.boardProfiles as never });
  if (has('tasks')) useBoardStore.setState({ tasks: state.tasks as never });
  if (has('boardManagerOpen')) useBoardStore.setState({ boardManagerOpen: state.boardManagerOpen });
  if (has('agentList')) useConfigStore.setState({ agentList: state.agentList as never });
  if (has('hosts')) useSshStore.setState({ hosts: state.hosts as never });
  if (state.addProject === 'chooser' || state.addProject === 'closed') useSshStore.setState({ addProjectDialog: { kind: state.addProject } });
  else if (state.addProject) useSshStore.setState({ addProjectDialog: { kind: 'remote', hostId: state.addProject.hostId } });
  if (has('worktreesEnabled') || has('defaultBaseBranch') || has('permissionMode') || has('execution')) {
    useConfigStore.setState(({ config }) => {
      const git = { ...config.git, worktreesEnabled: state.worktreesEnabled ?? config.git.worktreesEnabled, defaultBaseBranch: state.defaultBaseBranch ?? config.git.defaultBaseBranch };
      const agent = { ...config.agent, permissionMode: state.permissionMode ?? config.agent.permissionMode, execution: state.execution ?? config.agent.execution };
      const next = { ...config, git, agent, hasCompletedFirstRun: true } as typeof config;
      return { config: next, globalConfig: next };
    });
  }
  if (has('working')) {
    useSessionStore.setState({
      sessions: state.working ? [{ id: 's', workflowId: 'w', status: 'running' } as never] : [], sessionActivity: state.working ? { s: 'thinking' } : {},
    });
  }
  if (state.open !== undefined) setOpen(state.open);
  if (state.report) useLeftoverProcessesStore.getState().addReport(state.report as LeftoverProcessReport);
  if (state.openReport) useLeftoverProcessesStore.getState().openReport(state.openReport);
}

function startOver() {
  for (const store of [useBoardStore, useConfigStore, useLeftoverProcessesStore, useProjectStore, useSessionStore, useSshStore, useToastStore, useWorkflowStore]) {
    (store as { setState: (state: unknown, replace: true) => void }).setState((store as { getInitialState: () => unknown }).getInitialState(), true);
  }
  useWorkflowStore.setState({ selectedWorkflowId: 'w' });
  invalidateGitBranchesCache();
  invalidateProjectProbeCache();
  resetRendererFailureReports();
}

/** Keeps the value its field changes, as the screen around it does. */
function useKept<Value>(name: string, first: Value): [Value, (value: Value) => void] {
  const [value, setValue] = useState(first);
  return [value, (next) => { tell(name)(next); setValue(next); }];
}

type Props = Record<string, unknown>;
const DRAWS: Record<string, (given: { props: Props }) => ReactNode> = {
  combobox: function Shown({ props: { hasIcon, ...props } }) {
    const [value, setValue] = useKept('change', props.value as string);
    const rest = props as unknown as ComponentProps<typeof Combobox>;
    return <Combobox {...rest} value={value} onChange={setValue} onOpen={() => tell('open')()} leadingIcon={hasIcon ? <Globe size={14} /> : undefined} />;
  },
  font: function Shown({ props }) {
    const [value, setValue] = useKept('change', props.value as string);
    return <FontCombobox {...(props as unknown as ComponentProps<typeof FontCombobox>)} value={value} onChange={setValue} />;
  },
  model: function Shown({ props }) {
    const [value, setValue] = useKept('change', props.value as string);
    return <ModelCombobox {...(props as unknown as ComponentProps<typeof ModelCombobox>)} value={value} onChange={setValue} onOpen={() => tell('open')()} />;
  },
  icons: function Shown({ props }) {
    const [icon, setIcon] = useKept('select', props.selectedIcon as string | null);
    return (
      <IconPickerDialog
        {...(props as unknown as ComponentProps<typeof IconPickerDialog>)}
        selectedIcon={icon}
        usedIcons={new Set(props.usedIcons as string[])}
        onSelect={setIcon}
        onClose={() => tell('close')()}
      />
    );
  },
  branch: function Shown({ props: { isAnchored, ...props } }) {
    const [value, setValue] = useKept('change', props.value as string);
    const [open, setOpen] = useKept('open', false);
    const anchorRef = useRef<HTMLButtonElement>(null);
    const picker = props as unknown as ComponentProps<typeof BranchPicker>;
    if (!isAnchored) return <BranchPicker {...picker} value={value} onChange={setValue} />;
    return (
      <>
        <button ref={anchorRef} type="button" data-testid="anchor" onClick={() => setOpen(!open)}>Anchor</button>
        <BranchPicker {...picker} value={value} onChange={setValue} open={open} onOpenChange={setOpen} hideTrigger anchorRef={anchorRef} />
      </>
    );
  },
  'branch-row': function Shown({ props: { isEditable, ...props } }) {
    const [name, setName] = useKept('name', (props.customBranchName as string | undefined) ?? '');
    const [base, setBase] = useKept('base', props.baseBranch as string);
    const [isWorktree, setIsWorktree] = useKept('worktree', props.effectiveWorktree as boolean);
    const row = props as unknown as ComponentProps<typeof TaskBranchRow>;
    return (
      <TaskBranchRow
        {...row}
        customBranchName={name}
        setCustomBranchName={isEditable ? setName : undefined}
        baseBranch={base}
        setBaseBranch={setBase}
        effectiveWorktree={isWorktree}
        setUseWorktree={setIsWorktree}
      />
    );
  },
  placement: function Shown({ props }) {
    const [value, setValue] = useKept('change', props.value as 'worktree' | 'project');
    return <WorktreePlacementControl {...(props as unknown as ComponentProps<typeof WorktreePlacementControl>)} value={value} onChange={setValue} />;
  },
  run: function Shown({ props }) {
    const [mode, setMode] = useKept('mode', props.runMode as TaskRunMode);
    const [agent, setAgent] = useKept('agent', '');
    const [model, setModel] = useKept('model', '');
    const [effort, setEffort] = useKept('effort', '');
    const [permission, setPermission] = useKept('permission', '');
    const [profile, setProfile] = useKept<string | null>('profile', null);
    return (
      <AdvancedOverridesSection
        swimlaneId="lane"
        runMode={mode}
        setRunMode={setMode}
        agentOverride={agent}
        setAgentOverride={setAgent}
        modelOverride={model}
        setModelOverride={setModel}
        effortOverride={effort}
        setEffortOverride={setEffort}
        permissionOverride={permission}
        setPermissionOverride={setPermission}
        profileId={profile}
        setProfileId={setProfile}
      />
    );
  },
  limit: ({ props }) => <DescriptionLimitNote overage={props.overage as number} />,
  leftover: () => <LeftoverProcessesDialog />,
  missing: () => <ProjectPathMissingDialog />,
  'add-project': () => <AddProjectDialogs />,
  changes: ({ props }) => <TaskChangesDialog task={props.task as never} onClose={() => tell('close')()} />,
  'new-task': function Shown({ props }) {
    const [isOpen, setIsOpen] = useState(true);
    setOpen = setIsOpen;
    if (!isOpen) return null;
    const workflow = props.workflow as { saves: boolean } | undefined;
    const planned = workflow && { ...workflow, onSubmit: async (input: unknown) => { tell('submit')(input); return workflow.saves; } };
    return <NewTaskDialog swimlaneId="lane" onClose={() => { tell('close')(); setIsOpen(false); }} workflow={planned as never} />;
  },
};

function Walked() {
  const [shown, setShown] = useState<{ walk: Walk | null; turn: number }>({ walk: null, turn: 0 });
  const stage: Stage = {
    show: (text) => {
      const walk = JSON.parse(text) as Walk | null;
      flushSync(() => setShown(({ turn }) => ({ walk: null, turn })));
      startOver();
      heard = [];
      answers = walk?.answers ?? {};
      fill(walk?.state ?? {});
      flushSync(() => setShown(({ turn }) => ({ walk, turn: turn + 1 })));
    },
    set: (state) => flushSync(() => fill(JSON.parse(state) as State)),
    answers: (more) => { answers = { ...answers, ...(JSON.parse(more) as Answers) }; },
    heard: () => {
      const toasts = useToastStore.getState().toasts.map((toast) => [toast.variant, toast.title, toast.message]);
      return JSON.stringify({ asked: heard.splice(0), toasts, settings: [useConfigStore.getState().settingsOpen, useBoardStore.getState().boardManagerOpen] });
    },
  };
  Object.assign(window, { stage });
  const Draw = shown.walk && DRAWS[shown.walk.draw];
  return (
    <main data-walk="true">
      {Draw && <div key={shown.turn} style={{ width: `${shown.walk?.width ?? 400}px`, margin: '24px' }}><Draw props={shown.walk?.props ?? {}} /></div>}
    </main>
  );
}

document.documentElement.className = `theme-${new URLSearchParams(location.search).get('theme') ?? 'night'}`;
holdMain();
setRendererFailureSink((_, { area, op }) => { heard.push(['report', [area, op]]); });
await activateLocale('en');
createRoot(document.getElementById('root')!).render(<I18nProvider i18n={i18n}><Walked /></I18nProvider>);
