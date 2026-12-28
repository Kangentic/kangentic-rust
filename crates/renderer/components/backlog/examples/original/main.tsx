/**
 * The original's components, to compare the port's with. `?page=issues` has the cases of `../pages/issues.rs`, and
 * `?page=walks` the stage `walk.ts` plays on. TypeScript, because the original is. `npx vite --port 5199` serves
 * it at `/crates/renderer/components/backlog/examples/original/index.html`.
 */
import { useState, type ReactNode } from 'react';
import { createRoot } from 'react-dom/client';
import { flushSync } from 'react-dom';
import { i18n } from '@lingui/core';
import { I18nProvider } from '@lingui/react';
import { Globe, KeyRound } from 'lucide-react';
import '../../../../../../src/renderer/index.css';
import { activateLocale } from '../../../../../../src/renderer/i18n';
import type { AppConfig, BacklogTask, ImportSource, IssueLinkRefusal, Swimlane, Task, TaskIssueLink, TaskIssueLinkChanges } from '../../../../../../src/shared/types';
import { resetRendererFailureReports, setRendererFailureSink } from '../../../../../../src/renderer/utils/renderer-failure';
import { KebabMenu } from '../../../../../../src/renderer/components/KebabMenu';
import {
  ConnectChoices, ConnectError, ConnectField, ConnectFooter, ConnectFootnote, ConnectOpenLink, ConnectSteps, ConnectStepText, ConnectWaiting,
} from '../../../../../../src/renderer/components/backlog/connect/ConnectParts';
import { BacklogContextMenu } from '../../../../../../src/renderer/components/backlog/BacklogContextMenu';
import { BacklogDialogs } from '../../../../../../src/renderer/components/backlog/BacklogDialogs';
import { BacklogView } from '../../../../../../src/renderer/components/backlog/BacklogView';
import { backlogMinTableWidth, useBacklogColumns } from '../../../../../../src/renderer/components/backlog/view/useBacklogColumns';
import { columnCellProps } from '../../../../../../src/renderer/components/DataTable';
import { ImportDialog } from '../../../../../../src/renderer/components/backlog/ImportDialog';
import { ImportPopover } from '../../../../../../src/renderer/components/backlog/ImportPopover';
import { ImportSubmenuBack, ImportSubmenuHeader } from '../../../../../../src/renderer/components/backlog/ImportSubmenu';
import { PROVIDERS, type ProviderSetupDialogProps } from '../../../../../../src/renderer/components/backlog/import-providers';
import { LabelsPopover } from '../../../../../../src/renderer/components/backlog/manage-labels/LabelsPopover';
import { PrioritiesPopover } from '../../../../../../src/renderer/components/backlog/manage-labels/PrioritiesPopover';
import { IssueKebabItems } from '../../../../../../src/renderer/components/issue-links/IssueKebabItems';
import { IssuesField } from '../../../../../../src/renderer/components/issue-links/IssuesField';
import { requestIssueLinksFocus } from '../../../../../../src/renderer/components/issue-links/issue-links-focus';
import { pendingIssueLookup } from '../../../../../../src/renderer/components/issue-links/pending-issue-lookups';
import { AsanaSetupDialog } from '../../../../../../src/renderer/components/asana/AsanaSetupDialog';
import { BitbucketConnectDialog } from '../../../../../../src/renderer/components/backlog/bitbucket/BitbucketConnectDialog';
import { GitLabConnectDialog } from '../../../../../../src/renderer/components/backlog/gitlab/GitLabConnectDialog';
import { JiraConnectDialog } from '../../../../../../src/renderer/components/jira/JiraConnectDialog';
import { TrelloBoardPicker } from '../../../../../../src/renderer/components/trello/TrelloBoardPicker';
import { TrelloSetupDialog } from '../../../../../../src/renderer/components/trello/TrelloSetupDialog';
import { TOOLBAR_COLLAPSE } from '../../../../../../src/renderer/components/board/toolbar-collapse';
import { useBacklogStore } from '../../../../../../src/renderer/stores/backlog-store';
import { useBoardStore } from '../../../../../../src/renderer/stores/board-store';
import { useConfigStore } from '../../../../../../src/renderer/stores/config-store';
import { usePrSignInStore } from '../../../../../../src/renderer/stores/pr-sign-in-store';
import { useProjectStore } from '../../../../../../src/renderer/stores/project-store';
import { useSessionStore } from '../../../../../../src/renderer/stores/session-store';
import { useToastStore } from '../../../../../../src/renderer/stores/toast-store';
import type { Stage, Walk } from './walk';

const nothing = () => {};

function Case({ name, children }: { name: string; children: ReactNode }) {
  return <section data-case={name} style={{ width: 480, padding: 12 }}>{children}</section>;
}

const link = (number: string, title: string | null): TaskIssueLink => ({
  url: `https://github.com/acme/web/issues/${number}`, tracker: 'github', issue_id: number, display_id: `#${number}`, repository: 'acme/web', title,
});
const saved: TaskIssueLink[] = [
  link('1089', 'The menu closes when the pointer leaves it'),
  { url: 'https://linear.app/acme/issue/ENG-7', tracker: 'linear', issue_id: 'ENG-7', display_id: 'ENG-7', repository: 'acme', title: null },
];

function Editing({ issueLinks }: { issueLinks: TaskIssueLink[] }) {
  const [changes, setChanges] = useState<TaskIssueLinkChanges>({});
  return <IssuesField taskId="t" projectId="p" issueLinks={issueLinks} changes={changes} onChange={setChanges} />;
}

function Kebab({ issueLinks }: { issueLinks: TaskIssueLink[] }) {
  return (
    <KebabMenu>
      {(close) => <IssueKebabItems task={{ id: 't', issue_links: issueLinks } as Task} close={close} onLinkIssue={nothing} />}
    </KebabMenu>
  );
}

function Issues() {
  const [text, setText] = useState('');
  const icon = <KeyRound size={14} />;
  return (
    <main data-gallery="true" style={{ height: '100vh', overflowY: 'auto' }}>
      <Case name="no-issues"><Editing issueLinks={[]} /></Case>
      <Case name="issues"><Editing issueLinks={saved} /></Case>
      <Case name="kebab-one"><Kebab issueLinks={[link('1089', null)]} /></Case>
      <Case name="kebab-many"><Kebab issueLinks={saved} /></Case>
      <Case name="choices">
        <ConnectChoices
          onChoose={nothing}
          choices={[
            { id: 'browser', icon: <Globe size={16} />, label: 'Browser', sublabel: 'Say yes there', accent: true, testId: 'choose-browser' },
            { id: 'token', icon, label: 'Token', sublabel: 'Paste one', testId: 'choose-token' },
          ]}
        />
      </Case>
      <Case name="steps">
        <ConnectSteps
          steps={[
            { title: 'Create a token', content: <><ConnectStepText>Do it there</ConnectStepText><ConnectOpenLink href="https://example.com" label="Open settings" testId="open" /></> },
            {
              title: 'Paste it',
              content: (
                <>
                  <ConnectField id="token" label="Token" value={text} onChange={setText} placeholder="abc" secret testId="token" />
                  <ConnectError message="It said no" testId="error" />
                  <ConnectFootnote />
                </>
              ),
            },
          ]}
        />
      </Case>
      <Case name="waiting"><ConnectWaiting message="Approve it in the browser" onReopen={nothing} testIdPrefix="jira" /></Case>
      <Case name="footers">
        <ConnectFooter onCancel={nothing} testIdPrefix="one" />
        <ConnectFooter onBack={nothing} onCancel={nothing} onConnect={nothing} submitting testIdPrefix="two" />
      </Case>
      <Case name="submenu">
        <ImportSubmenuHeader icon={icon} heading="GitLab" trailing={icon} />
        <ImportSubmenuBack onBack={nothing} />
      </Case>
    </main>
  );
}

const REFUSALS: Record<string, IssueLinkRefusal> = { own: 'own-pull-request', remote: 'no-remote', missing: 'not-found' };
window.electronAPI.tasks.resolveIssueLink = async (text) => {
  const trimmed = text.trim();
  if (trimmed === 'throw') throw new Error('The network is down');
  if (trimmed.startsWith('#')) return { ok: true, link: link(trimmed.slice(1), 'Found') };
  return { ok: false, refusal: REFUSALS[trimmed] ?? 'not-an-issue', message: '' };
};

// The stage of the walks. Main answers nothing by itself.
let heard: unknown[] = [];
const waiting: { channel: string; resolve: (value: unknown) => void; reject: (error: Error) => void }[] = [];
const held = (channel: string, names: string[]) => (...values: unknown[]) => {
  heard.push(['asked', channel, Object.fromEntries(names.flatMap((name, index) => (values[index] == null ? [] : [[name, values[index]]])))]);
  return new Promise<never>((resolve, reject) => { waiting.push({ channel, resolve: resolve as (value: unknown) => void, reject }); });
};
const next = (channel: string) => {
  const index = waiting.findIndex((call) => call.channel === channel);
  return index < 0 ? undefined : waiting.splice(index, 1)[0];
};
const told = (what: string) => (value?: unknown) => { heard.push(value === undefined ? ['told', what] : ['told', what, value]); };

/** The settings main keeps, which take a change at once. */
let config: AppConfig;

function holdMain() {
  const { agent, backlog, backlogAttachments, dialog, git, shell, tasks } = window.electronAPI;
  Object.assign(window.electronAPI.config, {
    get: async () => config,
    getGlobal: async () => config,
    set: async (patch: Partial<AppConfig>) => {
      heard.push(['asked', 'config:set', { config: patch }]);
      config = { ...config, ...patch };
      return { persisted: true };
    },
  });
  Object.assign(agent, { summarize: held('agent:summarize', ['input']) });
  Object.assign(backlogAttachments, {
    list: held('backlogAttachment:list', ['backlogTaskId']),
    remove: held('backlogAttachment:remove', ['id']),
    getDataUrl: held('backlogAttachment:getDataUrl', ['id']),
    open: held('backlogAttachment:open', ['id']),
  });
  Object.assign(git, { prSignInsMissing: held('git:prSignInsMissing', ['prUrls']) });
  Object.assign(tasks, { resolvePr: held('task:resolvePr', ['taskId', 'projectId']), resolveIssueLink: held('task:resolveIssueLink', ['text', 'projectId', 'taskId']) });
  Object.assign(dialog, { selectFolder: held('dialog:selectFolder', ['options']) });
  Object.assign(backlog, {
    importCheckCli: held('backlog:importCheckCli', ['source', 'repository']),
    importSourcesList: held('backlog:importSourcesList', []),
    importSourcesAdd: held('backlog:importSourcesAdd', ['input']),
    importSourcesUpdate: held('backlog:importSourcesUpdate', ['input']),
    importSourcesRemove: held('backlog:importSourcesRemove', ['id']),
    importGetCached: held('backlog:importGetCached', ['input']),
    importReconcile: held('backlog:importReconcile', ['input']),
    importExecute: held('backlog:importExecute', ['input']),
    list: held('backlog:list', []),
    create: held('backlog:create', ['input']),
    update: held('backlog:update', ['input']),
    delete: held('backlog:delete', ['id']),
    bulkDelete: held('backlog:bulk-delete', ['ids']),
    promote: held('backlog:promote', ['input']),
    reorder: held('backlog:reorder', ['ids', 'movedId']),
    renameLabel: held('backlog:renameLabel', ['oldName', 'newName']),
    deleteLabel: held('backlog:deleteLabel', ['name']),
    remapPriorities: held('backlog:remapPriorities', ['mapping']),
  });
  const server = (area: 'gitlab' | 'bitbucket') => ({
    authStatus: held(`boards:${area}:authStatus`, ['target']),
    detectServer: held(`boards:${area}:detectServer`, ['siteOrUrl']),
    connectToken: held(`boards:${area}:connectToken`, ['input']),
    signIn: held(`boards:${area}:signIn`, ['site']),
    reopenSignIn: held(`boards:${area}:reopenSignIn`, []),
    cancelSignIn: held(`boards:${area}:cancelSignIn`, []),
  });
  Object.assign(shell, { openExternal: held('shell:openExternal', ['url']), openPath: held('shell:openPath', ['dirPath']) });
  Object.assign(backlog.asana, { authStatus: held('boards:asana:authStatus', []), setPat: held('boards:asana:setPat', ['input']) });
  Object.assign(backlog.jira, {
    authStatus: held('boards:jira:authStatus', ['target']),
    detectSite: held('boards:jira:detectSite', ['siteOrUrl']),
    connect: held('boards:jira:connect', ['input']),
    signIn: held('boards:jira:signIn', ['input']),
    reopenSignIn: held('boards:jira:reopenSignIn', []),
    cancelSignIn: held('boards:jira:cancelSignIn', []),
  });
  Object.assign(backlog.trello, {
    authStatus: held('boards:trello:authStatus', []),
    connect: held('boards:trello:connect', ['input']),
    openApproval: held('boards:trello:openApproval', ['input']),
    signIn: held('boards:trello:signIn', []),
    reopenSignIn: held('boards:trello:reopenSignIn', []),
    cancelSignIn: held('boards:trello:cancelSignIn', []),
    listBoards: held('boards:trello:listBoards', []),
  });
  Object.assign(backlog.gitlab, server('gitlab'));
  Object.assign(backlog.bitbucket, server('bitbucket'));
}

const DIALOGS: Record<string, React.ComponentType<ProviderSetupDialogProps>> = {
  asana: AsanaSetupDialog, jira: JiraConnectDialog, trello: TrelloSetupDialog, gitlab: GitLabConnectDialog, bitbucket: BitbucketConnectDialog,
};

/** What the list asks of the dialogs, which stand elsewhere. */
function Kept() {
  const kept = useBacklogStore();
  const { showNewDialog, editingItem, pendingDeleteId, pendingBulkDelete, importSource, scrollToBacklogId, backlogSearchQuery, selectedIds } = kept;
  const parts = [showNewDialog && 'new', editingItem?.id, pendingDeleteId, pendingBulkDelete && 'bulk', importSource?.id, scrollToBacklogId, backlogSearchQuery, [...selectedIds].join()];
  return <output>{parts.map((part) => part || '-').join(' | ')}</output>;
}

/** The dialogs, with buttons that open them. */
function Dialogs() {
  const items = useBacklogStore((state) => state.items);
  return (
    <>
      <button onClick={() => useBacklogStore.setState({ showNewDialog: true })}>A new one</button>
      {items.map((item) => <button key={item.id} onClick={() => useBacklogStore.setState({ editingItem: item })}>Edit {item.id}</button>)}
      <BacklogDialogs />
      <Kept />
    </>
  );
}

/** The cells of the list, with no table around them that waits for a height. */
function Cells({ menuItemId }: { menuItemId: string | null }) {
  const { items, selectedIds, toggleSelected, selectAll } = useBacklogStore();
  const { labelColors, priorities } = useConfigStore((state) => state.config.backlog);
  const columns = useBacklogColumns({ selectedIds, labelColors, priorityLevelCount: priorities.length, menuItemId, toggleSelected, selectAll, openRowMenu });
  const sorts = (item: BacklogTask) => columns.map((column) => column.sortValue?.(item) ?? '-').join(' | ');
  return (
    <table style={{ minWidth: backlogMinTableWidth(columns, true) }} data-without-grip={String(backlogMinTableWidth(columns, false))}>
      <thead><tr>{columns.map((column) => <th key={column.key} data-first={column.initialSortDirection ?? 'none'} {...columnCellProps(column)}>{column.headerRender?.(items)}{column.label}</th>)}</tr></thead>
      <tbody>{items.map((item) => <tr key={item.id} data-sorts={sorts(item)}>{columns.map((column) => <td key={column.key} {...columnCellProps(column)}>{column.render(item)}</td>)}</tr>)}</tbody>
    </table>
  );
}
const openRowMenu = (itemId: string) => told('menu')(itemId);

/** The form around the issues: what it would save, and the wait of its Save. */
function Editor({ issueLinks }: { issueLinks: TaskIssueLink[] }) {
  const [changes, setChanges] = useState<TaskIssueLinkChanges>({});
  const save = () => {
    const lookup = pendingIssueLookup('t');
    told('waits')(lookup !== null);
    void lookup?.then(told('found'));
  };
  return (
    <div style={{ width: 480 }}>
      <IssuesField taskId="t" projectId="p" issueLinks={issueLinks} changes={changes} onChange={setChanges} />
      <output>{[changes.add?.map((added) => added.url), changes.remove].map((urls) => urls?.join() ?? '-').join(' | ')}</output>
      <button onClick={save}>Save</button>
    </div>
  );
}

function Walked({ walk }: { walk: Walk }) {
  if (walk.draw === 'issues') return <Editor issueLinks={walk.props?.issueLinks as TaskIssueLink[]} />;
  if (walk.draw === 'issue-menu') {
    const { issueLinks, readOnly } = walk.props as unknown as { issueLinks: TaskIssueLink[]; readOnly?: boolean };
    return (
      <KebabMenu triggerTestId="menu">
        {(close) => <IssueKebabItems task={{ id: 't', issue_links: issueLinks } as Task} close={close} onLinkIssue={readOnly ? undefined : () => told('link')()} />}
      </KebabMenu>
    );
  }
  if (walk.draw === 'backlog') return <><div style={{ height: 500 }}><BacklogView /></div><Kept /></>;
  if (walk.draw === 'dialogs') return <Dialogs />;
  if (walk.draw === 'backlog-cells') return <Cells menuItemId={(walk.props?.menuItemId as string | undefined) ?? null} />;
  if (walk.draw === 'row-menu') {
    const { x, y, count, swimlanes } = walk.props as unknown as { x: number; y: number; count: number; swimlanes: Swimlane[] };
    return <BacklogContextMenu position={{ x, y }} swimlanes={swimlanes} selectedCount={count} onMoveToBoard={told('move')} onEdit={() => told('edit')()} onDelete={() => told('delete')()} onClose={() => told('close')()} />;
  }
  const Dialog = DIALOGS[walk.draw];
  if (Dialog) return <Dialog {...walk.props} onClose={() => told('close')()} onSaved={() => told('saved')()} />;
  const { inToolbar, labelHidden } = (walk.props ?? {}) as { inToolbar?: boolean; labelHidden?: boolean };
  const button = { collapse: inToolbar ? TOOLBAR_COLLAPSE.filterControl : undefined, labelHidden };
  if (walk.draw === 'import-popover') return <ImportPopover onOpenImportDialog={(source) => told('open')(source.id)} {...button} />;
  if (walk.draw === 'labels') return <LabelsPopover {...button} />;
  if (walk.draw === 'priorities') return <PrioritiesPopover {...button} />;
  if (walk.draw === 'import-dialog') {
    const { source } = walk.props as unknown as { source: ImportSource };
    return <ImportDialog source={source} onClose={() => told('close')()} onSourceReplaced={(replacement) => told('replaced')(replacement.id)} />;
  }
  const props = walk.props as { existingSources?: ImportSource[]; busy?: boolean; error?: string } | undefined;
  return (
    <div style={{ width: 300 }}>
      <TrelloBoardPicker
        provider={PROVIDERS.find((provider) => provider.id === 'trello')!}
        existingSources={props?.existingSources ?? []}
        onPick={told('pick')}
        onOpenExisting={(source) => told('open')(source.id)}
        onBack={() => told('back')()}
        onAuthFailed={told('auth-failed')}
        busy={props?.busy ?? false}
        error={props?.error ?? null}
      />
    </div>
  );
}

const defaults = useConfigStore.getState().config;
interface Filled {
  tasks?: Task[]; missingSignIns?: Record<string, string | null>;
  swimlanes?: Swimlane[]; selected?: string[]; notHydrated?: boolean; measured?: boolean; query?: string; priorityFilters?: number[]; labelFilters?: string[]; scrollTo?: string;
  adds?: boolean; edits?: BacklogTask; deletes?: string; deletesSelected?: boolean; imports?: ImportSource; named?: boolean;
  backlog?: BacklogTask[]; labelColors?: Record<string, string>; priorities?: AppConfig['backlog']['priorities']; skipDeleteConfirm?: boolean;
}
/** `agent_list` of `../pages/stage.rs`. */
const NAMING_AGENT = {
  name: 'claude', displayName: 'Claude Code', found: true, path: '/usr/bin/claude', version: '1.0.0', permissions: [], defaultPermission: 'default', supportsSummarize: true, supportsAnswerFromContext: true,
  answerCapabilities: { streaming: true, search: true, model: true, effort: true, defaultEffort: 'low' },
} as unknown as ReturnType<typeof useConfigStore.getState>['agentList'][number];
/** Whether the letters are as wide as the page's font makes them. */
let isMeasured = false;
function fill({
  tasks = [], missingSignIns = {}, backlog = [], labelColors = {}, priorities = defaults.backlog.priorities, skipDeleteConfirm = false, swimlanes = [], selected = [], notHydrated = false, measured = false, query = '', priorityFilters = [], labelFilters = [], scrollTo,
  adds = false, edits, deletes, deletesSelected = false, imports, named = false,
}: Filled = {}) {
  resetRendererFailureReports();
  isMeasured = measured;
  config = { ...defaults, backlog: { priorities, labelColors }, skipDeleteConfirm, ...(named && { automation: { agent: 'claude', model: 'sonnet' } }) };
  useConfigStore.setState({ config, globalConfig: config, agentList: [NAMING_AGENT] });
  useSessionStore.setState({ maximizedTasks: new Set() });
  useBacklogStore.setState({
    items: backlog, hydrated: !notHydrated, selectedIds: new Set(selected), backlogSearchQuery: query, backlogPriorityFilters: new Set(priorityFilters), backlogLabelFilters: new Set(labelFilters), scrollToBacklogId: scrollTo ?? null,
    showNewDialog: adds, editingItem: edits ?? null, pendingDeleteId: deletes ?? null, pendingBulkDelete: deletesSelected, importSource: imports ?? null,
  });
  useBoardStore.setState({ tasks, swimlanes, loadBoard: async () => { heard.push(['told', 'load-board']); } });
  usePrSignInStore.setState({ missingByUrl: missingSignIns, askInFlight: {} });
}

function Walks() {
  const [shown, setShown] = useState<{ walk: Walk | null; turn: number }>({ walk: null, turn: 0 });
  const stage: Stage = {
    show: (walk) => {
      if (walk !== 'null') waiting.length = 0;
      const shows = JSON.parse(walk) as Walk | null;
      if (shows) fill(shows.props as Filled | undefined);
      if (shows?.props?.asksFocus) requestIssueLinksFocus('t');
      flushSync(() => setShown(({ turn }) => ({ walk: shows, turn: turn + 1 })));
    },
    answer: (channel, value) => next(channel)?.resolve(JSON.parse(value)),
    refuse: (channel, message) => next(channel)?.reject(new Error(message)),
    heard: () => {
      resetRendererFailureReports();
      return JSON.stringify(heard.splice(0));
    },
  };
  Object.assign(window, { stage });
  return <main data-walk="true">{shown.walk && <Walked key={shown.turn} walk={shown.walk} />}</main>;
}

const query = new URLSearchParams(location.search);
document.documentElement.className = `theme-${query.get('theme') ?? 'night'}`;
const isWalks = query.get('page') === 'walks';
if (isWalks) {
  // As wide in every browser, and with none: `FixedText` of the port's stage.
  const measureText = CanvasRenderingContext2D.prototype.measureText;
  CanvasRenderingContext2D.prototype.measureText = function fixedText(text) {
    if (isMeasured) return measureText.call(this, text);
    return { width: text.length * (this.font.startsWith('500 ') ? 6.8 : 6.5) } as TextMetrics;
  };
  // A promise nobody waits for, as the list leaves them.
  window.addEventListener('unhandledrejection', (event) => event.preventDefault());
  holdMain();
  useProjectStore.setState({ currentProject: { id: 'p', path: '/mock/project' } as never });
  useToastStore.setState({ addToast: (toast) => { heard.push(['toast', toast]); return ''; } });
  setRendererFailureSink((_, { area, op }) => { heard.push(['reported', area, op]); });
}
await activateLocale('en');
createRoot(document.getElementById('root')!).render(<I18nProvider i18n={i18n}>{isWalks ? <Walks /> : <Issues />}</I18nProvider>);
