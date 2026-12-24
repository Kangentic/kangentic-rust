/**
 * The originals a walk can draw, and how a walk's state gets into their stores. The page of the walks uses it, and so
 * does `fixtures/record/markup.ts`, which draws the start of every walk without a browser.
 */
import { useRef, useState, type ReactNode } from 'react';
import { Bot, Zap } from 'lucide-react';
import { AutomationIcon, AutomationMarks } from '../../../../src/renderer/components/dialogs/board-manager/automation-icons';
import { DisabledSectionNotice, GroupHeading, SECTION_FULL_SPAN, SECTION_GRID_CLASS, SectionCard, SettingField } from '../../../../src/renderer/components/dialogs/board-manager/form-layout';
import { PatternLinesField } from '../../../../src/renderer/components/dialogs/board-manager/PatternLinesField';
import { ProfileBar } from '../../../../src/renderer/components/dialogs/board-manager/ProfileBar';
import { ProfileNameDialog } from '../../../../src/renderer/components/dialogs/board-manager/ProfileNameDialog';
import { TextMatchPatternsTip } from '../../../../src/renderer/components/dialogs/board-manager/TextMatchPatternsTip';
import { ProjectSidebar } from '../../../../src/renderer/components/sidebar/ProjectSidebar';
import { useBoardStore } from '../../../../src/renderer/stores/board-store';
import { useConfigStore } from '../../../../src/renderer/stores/config-store';
import { useProjectStore } from '../../../../src/renderer/stores/project-store';
import { useSessionStore } from '../../../../src/renderer/stores/session-store';
import { useSshStore } from '../../../../src/renderer/stores/ssh-store';
import { useToastStore } from '../../../../src/renderer/stores/toast-store';
import type { State } from '../../../../scripts/port-walk';

export function fill(state: State) {
  const has = (name: string) => name in state;
  if (has('projects')) useProjectStore.setState({ projects: state.projects as never });
  if (has('groups')) useProjectStore.setState({ groups: state.groups as never });
  if (has('open')) useProjectStore.setState(({ projects }) => ({ currentProject: projects.find(({ id }) => id === state.open) ?? null }));
  if (has('paused')) useProjectStore.getState().applyPausedTasks(state.paused as never);
  if (has('sessions')) useSessionStore.setState({ sessions: state.sessions as never });
  if (has('activity')) useSessionStore.setState({ sessionActivity: state.activity as never });
  if (has('hosts')) useSshStore.setState({ hosts: state.hosts as never });
}

export function startOver() {
  for (const store of [useBoardStore, useConfigStore, useProjectStore, useSessionStore, useSshStore, useToastStore]) {
    (store as { setState: (state: unknown, replace: true) => void }).setState((store as { getInitialState: () => unknown }).getInitialState(), true);
  }
}

export type Props = Record<string, unknown>;
/** Writes down that a component called one of its callbacks. */
export type Tell = (name: string) => (value?: unknown) => void;

function Layout() {
  return (
    <SectionCard id="trigger" label="Trigger" icon={Zap} info="Runs when a task enters." actions={<button type="button">Add</button>} className="mt-1">
      <div className={SECTION_GRID_CLASS}>
        <SettingField label="Agent" description="Which agent runs" hint={<span>Reset</span>}><input /></SettingField>
        <SettingField label="Model" className={SECTION_FULL_SPAN}><input /></SettingField>
      </div>
      <DisabledSectionNotice reason="Not for this column." />
      <GroupHeading label="On enter"><AutomationIcon name="bell" size={16} className="text-fg-muted" /></GroupHeading>
      <GroupHeading label="On exit"><AutomationIcon name="none" size={16} strokeWidth={1.75} /></GroupHeading>
      <SectionCard id="plain" label="Plain" icon={Bot}>Text</SectionCard>
    </SectionCard>
  );
}

function Patterns({ props, tell }: { props: Props; tell: Tell }) {
  const [value, setValue] = useState(props.value as string);
  const insert = useRef<((text: string) => void) | null>(null);
  return (
    <>
      <PatternLinesField
        value={value}
        onChange={(next) => { tell('change')(next); setValue(next); }}
        placeholder="Ready for review"
        disabled={props.disabled === true}
        testId="patterns"
        joinedRight={props.tip === true}
        endAdornment={props.tip === true ? <TextMatchPatternsTip /> : undefined}
        insertRef={insert}
        ariaLabel={props.name as string | undefined}
      />
      <button type="button" data-testid="insert" onClick={() => insert.current?.('{{title}}')}>Insert</button>
    </>
  );
}

function Profiles({ props, tell }: { props: Props; tell: Tell }) {
  const [activeProfileId, setActiveProfileId] = useState(props.activeProfileId as string | null);
  return (
    <ProfileBar
      profiles={props.profiles as never}
      activeProfileId={activeProfileId}
      disabled={props.disabled === true}
      onSelect={(id) => { tell('select')(id); setActiveProfileId(id); }}
      onNew={() => tell('new')()}
      onDuplicate={() => tell('duplicate')()}
      onRename={() => tell('rename')()}
      onDelete={() => tell('delete')()}
    />
  );
}

function ProfileName({ props, tell }: { props: Props; tell: Tell }) {
  const [value, setValue] = useState(props.value as string);
  return (
    <ProfileNameDialog
      mode={props.mode as 'new'}
      value={value}
      existingNames={props.existingNames as string[]}
      sourceName={props.sourceName as string}
      onChange={setValue}
      onConfirm={tell('confirm')}
      onCancel={() => tell('cancel')()}
    />
  );
}

export const DRAWS: Record<string, (given: { props: Props; tell: Tell }) => ReactNode> = {
  layout: Layout,
  marks: ({ props }) => <div className="flex gap-2"><AutomationMarks marks={props.marks as never} /></div>,
  patterns: Patterns,
  profileBar: Profiles,
  profileName: ProfileName,
  sidebar: ({ tell }) => <ProjectSidebar onToggleSidebar={() => tell('hide')()} />,
};
