/**
 * The originals a walk can draw, and how a walk's state gets into their stores. The page of the walks uses it, and so
 * does `fixtures/record/markup.ts`, which draws the start of every walk without a browser.
 */
import { useRef, useState, type ReactNode } from 'react';
import { Bot, Zap } from 'lucide-react';
import { BoardManagerDialog } from '../../../../../../src/renderer/components/dialogs/BoardManagerDialog';
import { CompletedTasksDialog } from '../../../../../../src/renderer/components/dialogs/CompletedTasksDialog';
import { AddAutomationPicker } from '../../../../../../src/renderer/components/dialogs/board-manager/AddAutomationPicker';
import { moveRow, replaceRow, setEnabled, type AutomationDraft } from '../../../../../../src/renderer/components/dialogs/board-manager/automation-drafts';
import { AutomationsPane } from '../../../../../../src/renderer/components/dialogs/board-manager/AutomationsPane';
import { ALL_COLUMNS_ID, ColumnRail, type RailRow } from '../../../../../../src/renderer/components/dialogs/board-manager/ColumnRail';
import { ColumnsOverview, type OverviewRow } from '../../../../../../src/renderer/components/dialogs/board-manager/ColumnsOverview';
import { EditAutomationDialog, FirstMessageDialog, type AutomationTemplatePickerProps } from '../../../../../../src/renderer/components/dialogs/board-manager/EditAutomationDialog';
import { AutomationIcon, AutomationMarks } from '../../../../../../src/renderer/components/dialogs/board-manager/automation-icons';
import { DisabledSectionNotice, GroupHeading, SECTION_FULL_SPAN, SECTION_GRID_CLASS, SectionCard, SettingField } from '../../../../../../src/renderer/components/dialogs/board-manager/form-layout';
import { PatternLinesField } from '../../../../../../src/renderer/components/dialogs/board-manager/PatternLinesField';
import { ProfileBar } from '../../../../../../src/renderer/components/dialogs/board-manager/ProfileBar';
import { ProfileNameDialog } from '../../../../../../src/renderer/components/dialogs/board-manager/ProfileNameDialog';
import { TextMatchPatternsTip } from '../../../../../../src/renderer/components/dialogs/board-manager/TextMatchPatternsTip';
import { TemplateVariablePicker } from '../../../../../../src/renderer/components/TemplateVariablePicker';
import { IsolatedIcon } from '../../../../../../src/renderer/components/IsolatedBadge';
import { ProjectSidebar } from '../../../../../../src/renderer/components/sidebar/ProjectSidebar';
import { useBoardStore } from '../../../../../../src/renderer/stores/board-store';
import { useConfigStore } from '../../../../../../src/renderer/stores/config-store';
import { useProjectStore } from '../../../../../../src/renderer/stores/project-store';
import { useSessionStore } from '../../../../../../src/renderer/stores/session-store';
import { useSshStore } from '../../../../../../src/renderer/stores/ssh-store';
import { useToastStore } from '../../../../../../src/renderer/stores/toast-store';
import type { State } from '../../../../../../scripts/port-walk';

export function fill(state: State) {
  const has = (name: string) => name in state;
  if (has('projects')) useProjectStore.setState({ projects: state.projects as never });
  if (has('groups')) useProjectStore.setState({ groups: state.groups as never });
  if (has('open')) useProjectStore.setState(({ projects }) => ({ currentProject: projects.find(({ id }) => id === state.open) ?? null }));
  if (has('paused')) useProjectStore.getState().applyPausedTasks(state.paused as never);
  // The next three came with the versions after 0.74.0, which draw them.
  if (has('boards')) useProjectStore.setState({ boardsByProject: state.boards } as never);
  if (has('folded')) useConfigStore.setState(({ globalConfig }) => ({ globalConfig: { ...globalConfig, foldedProjects: state.folded } }) as never);
  if (has('openBoards')) useConfigStore.setState(({ globalConfig }) => ({ globalConfig: { ...globalConfig, openBoardByProject: state.openBoards } }) as never);
  if (has('sessions')) useSessionStore.setState({ sessions: state.sessions as never });
  if (has('activity')) useSessionStore.setState({ sessionActivity: state.activity as never });
  if (has('backlog')) useConfigStore.setState(({ config }) => ({ config: { ...config, backlog: { ...config.backlog, ...state.backlog as object } } }));
  if (has('hosts')) useSshStore.setState({ hosts: state.hosts as never });
  if (has('agents')) useConfigStore.setState({ agentList: state.agents as never });
  if (has('models')) useConfigStore.setState(({ config }) => ({ config: { ...config, discoveredModelsByAgent: state.models as never } }));
  if (has('skipDeleteConfirm')) useConfigStore.setState(({ config }) => ({ config: { ...config, skipDeleteConfirm: state.skipDeleteConfirm as boolean } }));
  if (has('permissionMode')) useConfigStore.setState(({ config }) => ({ config: { ...config, agent: { ...config.agent, permissionMode: state.permissionMode as never } } }));
  if (has('swimlanes')) useBoardStore.setState({ swimlanes: state.swimlanes as never });
  if (has('tasks')) useBoardStore.setState({ tasks: state.tasks as never });
  if (has('archivedTasks')) useBoardStore.setState({ archivedTasks: state.archivedTasks as never });
  if (has('archivedTotalCount')) useBoardStore.setState({ archivedTotalCount: state.archivedTotalCount as number });
  if (has('archivedFullyLoaded')) useBoardStore.setState({ archivedFullyLoaded: state.archivedFullyLoaded as boolean });
  if (has('bulkDeleteProgress')) useBoardStore.setState({ bulkDeleteProgress: state.bulkDeleteProgress as never });
  if (has('automations')) useBoardStore.setState({ automations: state.automations as never, automationsLoaded: true });
  if (has('profiles')) useBoardStore.setState({ boardProfiles: state.profiles as never, boardProfilesLoaded: true });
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

/** As the board manager has it, which does not export its own. */
function VariablePicker({ onInsert, exclude, disabled, testId }: AutomationTemplatePickerProps) {
  return <TemplateVariablePicker context="automation" onInsert={onInsert} exclude={exclude} disabled={disabled} testId={testId} />;
}

function EditAutomation({ props, tell }: { props: Props; tell: Tell }) {
  return (
    <EditAutomationDialog
      {...props as { draft: never; column: never; columns: never; isNew: boolean; takenNames: string[]; automationAgentReady: boolean }}
      onOpenAutomationSettings={() => tell('settings')()}
      templatePicker={VariablePicker}
      onDone={tell('done')}
      onCancel={() => tell('cancel')()}
    />
  );
}

function FirstMessage({ props, tell }: { props: Props; tell: Tell }) {
  return (
    <FirstMessageDialog
      {...props as { message: null; filter: null; condition: null; automationAgentReady: boolean }}
      onOpenAutomationSettings={() => tell('settings')()}
      templatePicker={VariablePicker}
      onDone={tell('done')}
      onCancel={() => tell('cancel')()}
    />
  );
}

function Automations({ props, tell }: { props: Props; tell: Tell }) {
  const [drafts, setDrafts] = useState(props.drafts as AutomationDraft[]);
  const first = props.firstMessage as { enabled: boolean } | undefined;
  const [isFirstOn, setFirstOn] = useState(first?.enabled ?? false);
  const dirty = (props.dirty ?? []) as string[];
  return (
    <div style={{ display: 'flex', flexDirection: 'column', height: props.height as number | undefined }}>
      <AutomationsPane
        column={props.column as never}
        reportsTurnEnd={props.reportsTurnEnd as boolean | undefined}
        reportsUserMessages={props.reportsUserMessages as boolean | undefined}
        drafts={drafts}
        readOnly={props.readOnly === true}
        isDirty={({ id }) => dirty.includes(id)}
        onAdd={(trigger, anchor) => tell('add')([trigger, anchor.dataset.testid])}
        onEdit={({ id }) => tell('edit')(id)}
        onDelete={({ id }) => tell('delete')(id)}
        onToggle={(draft, enabled) => { tell('toggle')([draft.id, enabled]); setDrafts(setEnabled(drafts, draft.id, enabled)); }}
        onReorder={(id, trigger, index) => { tell('reorder')([id, trigger, index]); setDrafts(moveRow(drafts, id, trigger, index)); }}
        firstMessage={first && {
          ...first as unknown as { message: null; filter: null; condition: null; dirty: boolean },
          enabled: isFirstOn,
          onEdit: () => tell('editFirst')(),
          onToggle: (enabled) => { tell('toggleFirst')(enabled); setFirstOn(enabled); },
          onReset: () => tell('resetFirst')(),
        }}
      />
    </div>
  );
}

function AddAutomation({ props, tell }: { props: Props; tell: Tell }) {
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  return (
    <>
      <button type="button" data-testid="anchor" onClick={(event) => setAnchor(anchor ? null : event.currentTarget)} style={{ width: '100%' }}>Add</button>
      {anchor && (
        <AddAutomationPicker
          anchor={anchor}
          column={props.column as never}
          trigger={props.trigger as 'enter'}
          otherColumns={props.otherColumns as never}
          onPickType={tell('type')}
          onPickCopy={({ id }) => tell('copy')(id)}
          onClose={() => { tell('close')(); setAnchor(null); }}
        />
      )}
    </>
  );
}

function Rail({ props, tell }: { props: Props; tell: Tell }) {
  const [rows, setRows] = useState(props.rows as RailRow[]);
  const [activeId, setActiveId] = useState(props.activeId as string);
  return (
    <div style={{ display: 'flex', height: 420 }}>
      <ColumnRail
        rows={rows}
        activeId={activeId}
        onSelect={(id) => { tell('select')(id); setActiveId(id); }}
        onSelectOverview={() => { tell('overview')(); setActiveId(ALL_COLUMNS_ID); }}
        onReorder={(order) => { tell('reorder')(order); setRows(order.map((id) => rows.find((row) => row.id === id)!)); }}
        onAddColumn={() => tell('add')()}
        profileBar={props.bar === true ? <p>Profile</p> : undefined}
        structureLocked={props.locked === true}
      />
    </div>
  );
}

function Overview({ props, tell }: { props: Props; tell: Tell }) {
  const rows = (props.rows as (OverviewRow & { isIsolated?: boolean })[]).map(({ isIsolated, ...row }) => (isIsolated ? { ...row, session: { ...row.session, icon: <IsolatedIcon size={14} /> } } : row));
  return (
    <div style={{ display: 'flex', height: 420 }}>
      <ColumnsOverview rows={rows} onSelect={tell('select')} />
    </div>
  );
}

export const DRAWS: Record<string, (given: { props: Props; tell: Tell }) => ReactNode> = {
  addAutomation: AddAutomation,
  automations: Automations,
  boardManager: ({ props, tell }) => <BoardManagerDialog initialColumnId={props.initialColumnId as string | null} onClose={() => tell('close')()} />,
  columnRail: Rail,
  columnsOverview: Overview,
  completedTasks: ({ tell }) => <CompletedTasksDialog onClose={() => tell('close')()} />,
  editAutomation: EditAutomation,
  firstMessage: FirstMessage,
  layout: Layout,
  marks: ({ props }) => <div className="flex gap-2"><AutomationMarks marks={props.marks as never} /></div>,
  patterns: Patterns,
  profileBar: Profiles,
  profileName: ProfileName,
  sidebar: ({ tell }) => <ProjectSidebar onToggleSidebar={() => tell('hide')()} />,
};
