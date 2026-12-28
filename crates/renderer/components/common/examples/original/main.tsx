/**
 * The original's components with the data of `../pages/components.rs`, case by case, to compare the two.
 * TypeScript, because the original is. `npx vite --port 5199` serves it at
 * `/crates/renderer/components/common/examples/original/index.html`.
 */
import { useRef, useState, type ReactNode } from 'react';
import { createRoot } from 'react-dom/client';
import { i18n } from '@lingui/core';
import { I18nProvider } from '@lingui/react';
import { closestCenter, DndContext, DragOverlay, PointerSensor, useSensor, useSensors, type DragEndEvent } from '@dnd-kit/core';
import { arrayMove, SortableContext, sortableKeyboardCoordinates, verticalListSortingStrategy } from '@dnd-kit/sortable';
import { Inbox, Pencil, Trash2 } from 'lucide-react';
import type { TaskIssueLink } from '../../../../../../src/shared/types';
import '../../../../../../src/renderer/index.css';
import { activateLocale } from '../../../../../../src/renderer/i18n';
import { useConfigStore } from '../../../../../../src/renderer/stores/config-store';
import { DND_ACCESSIBILITY } from '../../../../../../src/renderer/utils/dnd-accessibility';
import { IntentKeyboardSensor } from '../../../../../../src/renderer/utils/intent-keyboard-sensor';
import { SHORTCUT_TEMPLATE_VARS } from '../../../../../../src/renderer/utils/template-vars';
import { ColumnGlyph, RegistryIcon, ShortcutGlyph } from '../../../../../../src/renderer/utils/swimlane-icons';
import { TOOLBAR_COLLAPSE, TOOLBAR_ROW_CLASS } from '../../../../../../src/renderer/components/board/toolbar-collapse';
import { ACTIVITY_MARK_NAMES, ActivityMark } from '../../../../../../src/renderer/components/ActivityMark';
import { BrandMark } from '../../../../../../src/renderer/components/BrandMark';
import { ButtonGroup } from '../../../../../../src/renderer/components/ButtonGroup';
import { CenteredSpinner } from '../../../../../../src/renderer/components/CenteredSpinner';
import { ChoiceCard } from '../../../../../../src/renderer/components/ChoiceCard';
import { ColumnPicker } from '../../../../../../src/renderer/components/ColumnPicker';
import { CountBadge } from '../../../../../../src/renderer/components/CountBadge';
import { DataTable, type DataTableColumn } from '../../../../../../src/renderer/components/DataTable';
import { DescriptionEditor } from '../../../../../../src/renderer/components/DescriptionEditor';
import { DisclosureSection } from '../../../../../../src/renderer/components/DisclosureSection';
import { ErrorBoundary } from '../../../../../../src/renderer/components/ErrorBoundary';
import { ExternalLinkButton } from '../../../../../../src/renderer/components/ExternalLinkButton';
import { Field } from '../../../../../../src/renderer/components/Field';
import { GlyphPicker } from '../../../../../../src/renderer/components/GlyphPicker';
import { HeaderActionButton } from '../../../../../../src/renderer/components/HeaderActionButton';
import { HostAddressInput } from '../../../../../../src/renderer/components/HostAddressInput';
import { IconBadge, type IconBadgeKind } from '../../../../../../src/renderer/components/IconBadge';
import { IconSlot } from '../../../../../../src/renderer/components/IconSlot';
import { IsolatedBadge, IsolatedIcon } from '../../../../../../src/renderer/components/IsolatedBadge';
import { KebabMenu, KebabMenuCheckItem, KebabMenuDivider, KebabMenuItem } from '../../../../../../src/renderer/components/KebabMenu';
import { LabelInput } from '../../../../../../src/renderer/components/LabelInput';
import { LaunchOverlay } from '../../../../../../src/renderer/components/LaunchOverlay';
import { MarkdownRenderer } from '../../../../../../src/renderer/components/MarkdownRenderer';
import { MultiSelectDropdown } from '../../../../../../src/renderer/components/MultiSelectDropdown';
import { NameFromPromptButton } from '../../../../../../src/renderer/components/NameFromPromptButton';
import { NumberStepper } from '../../../../../../src/renderer/components/NumberStepper';
import { OptionalTag } from '../../../../../../src/renderer/components/OptionalTag';
import { PanelErrorBoundary } from '../../../../../../src/renderer/components/PanelErrorBoundary';
import { LabelPillItems, Pill } from '../../../../../../src/renderer/components/Pill';
import { PrLink, PrOpenButton } from '../../../../../../src/renderer/components/PrLink';
import { ProjectsPicker } from '../../../../../../src/renderer/components/ProjectsPicker';
import { QrImage } from '../../../../../../src/renderer/components/QrImage';
import { RootRestartFailure } from '../../../../../../src/renderer/components/RootRestartFailure';
import { SegmentedControl, type SegmentedControlOption } from '../../../../../../src/renderer/components/SegmentedControl';
import { SettingText } from '../../../../../../src/renderer/components/SettingText';
import { StackChevron } from '../../../../../../src/renderer/components/StackChevron';
import { Tabs } from '../../../../../../src/renderer/components/Tabs';
import { TemplateTextField } from '../../../../../../src/renderer/components/TemplateTextField';
import { TemplateVariablePicker } from '../../../../../../src/renderer/components/TemplateVariablePicker';
import { ToggleCard, ToggleIndicator } from '../../../../../../src/renderer/components/ToggleCard';
import { ToolbarSearchFilter } from '../../../../../../src/renderer/components/ToolbarSearchFilter';
import { Tooltip } from '../../../../../../src/renderer/components/Tooltip';
import { AgentLogo, ArtifactPlatformLogo } from '../../../../../../src/renderer/components/VendorMark';
import { PriorityBadge } from '../../../../../../src/renderer/components/backlog/PriorityBadge';
import { PriorityMeter } from '../../../../../../src/renderer/components/backlog/PriorityMeter';
import { TaskPills } from '../../../../../../src/renderer/components/backlog/TaskPills';
import { AttachmentChipStrip } from '../../../../../../src/renderer/components/dialogs/AttachmentChipStrip';
import { BaseDialog, DialogFooterActions as PlainFooterActions } from '../../../../../../src/renderer/components/dialogs/BaseDialog';
import { ConfirmDialog } from '../../../../../../src/renderer/components/dialogs/ConfirmDialog';
import { DialogFooterActions } from '../../../../../../src/renderer/components/dialogs/DialogFooterActions';
import { MaximizeOnDoubleClick } from '../../../../../../src/renderer/components/dialogs/MaximizeOnDoubleClick';
import { MaximizeToggleButton } from '../../../../../../src/renderer/components/dialogs/dialog-maximize';
import { PriorityLabelsRow } from '../../../../../../src/renderer/components/dialogs/PriorityLabelsRow';
import { compressClipboardImage, encodeImageFileAsPng } from '../../../../../../src/renderer/components/dialogs/image-compress';
import { IssueChip } from '../../../../../../src/renderer/components/issue-links/IssueChip';

const LABEL_COLORS: Record<string, string> = { bug: '#ef4444', docs: '#3b82f6' };
const ALL_LABELS = ['bug', 'design', 'docs', 'performance'];
const PRIORITIES = [
  { label: 'None', color: '#6b7280' },
  { label: 'Low', color: '#3b82f6' },
  { label: 'High', color: '#f97316' },
];
const FILES = ['src/main.ts', 'src/menu.ts', 'docs/menu.md'];
const MARKDOWN = `# Heading

Some **bold**, *leaning* and \`code\` text with [a link](https://example.com).

- one
- two
  1. inner

- [x] done
- [ ] open

> A quote

| Name | Count |
| :--- | ---: |
| a | 1 |

\`\`\`ts
const answer = 42;
\`\`\`

---

~~gone~~ https://example.com/path.`;
const DOCUMENT = `<h1 align="center">Sample</h1>

<p align="center"><a href="#a-list">To the list</a> and <img src="images/shot.png" alt="A shot" width="16"></p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/dark.png">
  <img src="images/light.png" alt="Of the theme" width="16">
</picture>

## A list

- [listed](docs/menu.md#top), [not listed](docs/other.md) and [on the web](https://example.com)
- ![gone](images/gone.png) with a note[^1]

> [!NOTE]
> Worth knowing.

> [!WARNING]
> Worth more.

<details><summary>More</summary><div>Inside <kbd>Ctrl</kbd> H<sub>2</sub>O</div></details>

\`\`\`ts
const answer = 42;
\`\`\`

\`\`\`
plain
\`\`\`

[^1]: The note.`;

/** One component or a few of a kind. Each has the same name, order and data in the port's page. */
function Case({ name, children, width = 640 }: { name: string; children: ReactNode; width?: number }) {
  return (
    <section data-case={name} style={{ position: 'relative', width, padding: 16 }}>
      {children}
    </section>
  );
}

function Row({ children }: { children: ReactNode }) {
  return <div style={{ display: 'flex', flexWrap: 'wrap', alignItems: 'center', gap: 8 }}>{children}</div>;
}

/** What a component said last, as text. */
function Said({ children }: { children: string }) {
  return <output style={{ display: 'block' }}>{children}</output>;
}

const small = <Inbox size={14} />;

function Document() {
  const [said, setSaid] = useState('');
  const isDark = document.documentElement.classList.contains('theme-night');
  return (
    <Case name="document">
      <MarkdownRenderer
        content={DOCUMENT}
        documentOptions={{
          baseFilePath: 'README.md',
          colorScheme: isDark ? 'dark' : 'light',
          isFileListed: (path) => path === 'docs/menu.md',
          openFile: (path, anchor) => setSaid(`open ${path} ${anchor}`),
          scrollToAnchor: (anchor) => setSaid(`scroll ${anchor}`),
          loadImage: async (path) => (path === 'images/gone.png' ? null : PIXEL),
          highlight: async (code, language) => (language === 'ts' ? `<span style="color: #3b82f6">${code}</span>` : null),
        }}
      />
      <Said>{said}</Said>
    </Case>
  );
}

/** What becomes of a picture that is picked. */
function Pictures() {
  const [said, setSaid] = useState('');
  const pick = async (file: File) => {
    const { file: kept, compressed } = await compressClipboardImage(file);
    const png = await encodeImageFileAsPng(file);
    const sum = png?.reduce((total, byte) => total + byte, 0);
    setSaid(`${kept.name} ${kept.type} ${kept.size} ${compressed} ${png?.length ?? 'none'} ${sum ?? 'none'}`);
  };
  return (
    <Case name="pictures">
      <input
        type="file"
        data-testid="picture"
        onChange={(event) => {
          const file = event.target.files?.[0];
          if (file) void pick(file);
        }}
      />
      <Said>{said}</Said>
    </Case>
  );
}

function Marks() {
  return (
    <>
      <Case name="marks">
        <Row>
          {ACTIVITY_MARK_NAMES.map((mark) => <ActivityMark key={mark} mark={mark} size={20} className="text-active" />)}
          <ActivityMark mark="agent-idle" aria-label="Idle" />
          <BrandMark className="w-8 h-8" />
          <BrandMark className="w-8 h-8" mono />
          <AgentLogo agent="claude" label="An agent" />
          <AgentLogo agent="codex" />
          <AgentLogo agent="nobody" />
          <ArtifactPlatformLogo platformId="github" />
          <ArtifactPlatformLogo platformId="figma" size={20} label="Figma" />
          <ArtifactPlatformLogo platformId={null} />
        </Row>
      </Case>
      <Case name="column-icons">
        <Row>
          <ColumnGlyph column={{ icon: 'rocket', role: null }} size={18} color="#f97316" />
          <ColumnGlyph column={{ icon: null, role: 'todo' }} size={18} />
          <ColumnGlyph column={{ icon: null, role: null }} size={18} color="#22c55e" />
          <ColumnGlyph column={{ icon: null, role: null }} size={12} />
          <RegistryIcon name="circle-check-big" size={16} />
          <RegistryIcon name="no-such-icon" fallback={Inbox} size={16} />
          <ShortcutGlyph name={null} size={16} />
          <ShortcutGlyph name="play" size={16} className="text-accent-fg" />
        </Row>
      </Case>
      <Case name="badges">
        <Row>
          <CountBadge count={21} />
          <CountBadge count={3} variant="solid" size="xs" />
          <CountBadge count={12} variant="solid" tone="danger" />
          {(['problems', 'ready', 'uncommitted', 'unpushed', 'running', 'idle', 'attention'] as IconBadgeKind[]).map((kind) => (
            <span key={kind} style={{ position: 'relative', width: 20, height: 20 }}><IconBadge kind={kind} /></span>
          ))}
          <IconBadge kind="ready" placement="tip" />
          <IconSlot size={18}>{small}</IconSlot>
          <StackChevron />
          <OptionalTag />
          <IsolatedIcon size={14} />
          <IsolatedBadge />
          <ToggleIndicator checked />
          <ToggleIndicator checked={false} />
        </Row>
      </Case>
      <Case name="pills">
        <Row>
          {(['xs', 'sm', 'md', 'lg', 'card'] as const).map((size) => <Pill key={size} size={size} className="bg-surface-hover">Text</Pill>)}
          <Pill size="icon" className="bg-surface-hover">{small}</Pill>
          <Pill shape="square" justify="start" onClick={() => {}} className="bg-surface-hover">{small}Go</Pill>
          <Pill onClick={() => {}} disabled className="bg-surface-hover">Off</Pill>
          <LabelPillItems labels={['bug', 'design']} labelColors={LABEL_COLORS} />
          <LabelPillItems labels={['bug', 'design']} labelColors={LABEL_COLORS} size="card" />
        </Row>
      </Case>
      <Case name="priorities">
        <Row>
          {[0, 1, 2, 3, 4, 9].map((priority) => <PriorityBadge key={priority} priority={priority} showNone />)}
          <PriorityBadge priority={3} variant="bare" />
          <PriorityBadge priority={3} variant="inline" />
          <PriorityMeter level={2} levelCount={5} color="#f59e0b" />
          <TaskPills priority={2} labels={['bug', 'design']} labelColors={LABEL_COLORS} />
          <TaskPills priority={4} labels={['docs']} labelColors={LABEL_COLORS} size="card" />
        </Row>
      </Case>
      <Case name="waiting"><CenteredSpinner className="h-20" /></Case>
      <Case name="launch"><div style={{ position: 'relative', height: 160 }}><LaunchOverlay label="Starting the agent" /></div></Case>
      <Case name="markdown"><MarkdownRenderer content={MARKDOWN} /></Case>
      <Document />
      <Case name="qr"><QrImage value="https://example.com/pair?code=123456" alt="A code" testId="qr" /></Case>
    </>
  );
}

type View = 'board' | 'backlog' | 'off';
const VIEWS: SegmentedControlOption<View>[] = [
  { value: 'board', label: 'Board', icon: small, testId: 'view-board', tip: 'The columns' },
  { value: 'backlog', label: 'Backlog', ariaLabel: 'Backlog, 7', trailing: <CountBadge count={7} />, testId: 'view-backlog' },
  { value: 'off', label: 'Off', disabled: true, disabledReason: 'Not now', testId: 'view-off' },
];
const TABS = [
  { id: 'one', label: 'Overview', icon: small },
  { id: 'two', label: 'Changes', icon: small, badge: <CountBadge count={7} /> },
  { id: 'three', label: 'Artifacts', icon: small },
];

function Controls() {
  const [letter, setLetter] = useState('b');
  const [view, setView] = useState<View>('board');
  const [tab, setTab] = useState('one');
  const [checked, setChecked] = useState(false);
  const [count, setCount] = useState(2);
  const [said, setSaid] = useState('');
  return (
    <>
      <Case name="button-group">
        <Row>
          <ButtonGroup options={[{ value: 'a', label: 'A' }, { value: 'b', label: 'B' }]} value={letter} onChange={setLetter} label="Group by" icon={small} />
          <ButtonGroup options={[{ value: 'a', label: 'A' }, { value: 'b', label: 'B' }]} value={letter} onChange={setLetter} size="sm" ariaLabel="Letters" />
        </Row>
      </Case>
      <Case name="segmented">
        <Row>
          <SegmentedControl options={VIEWS} value={view} onChange={setView} ariaLabel="View" testId="view" />
          <SegmentedControl options={VIEWS} value={view} onChange={setView} ground="raised" tight />
          <SegmentedControl options={VIEWS} value={view} onChange={setView} quiet />
          <SegmentedControl options={VIEWS} value={view} onChange={setView} disabled />
        </Row>
        <SegmentedControl options={VIEWS} value={view} onChange={setView} fullWidth />
      </Case>
      <Case name="tabs">
        <Tabs tabs={TABS} selectedId={tab} onSelect={setTab} ariaLabel="Places" idPrefix="places" testId="tabs" trailing={small} />
        <div style={{ width: 180 }}>
          <Tabs tabs={TABS} selectedId={tab} onSelect={setTab} ariaLabel="Places" idPrefix="narrow" testId="narrow" fit="icons-then-scroll" />
        </div>
      </Case>
      <Case name="cards">
        <ToggleCard label="Sound" description="Plays one when an agent needs you" checked={checked} onChange={setChecked} icon={small} info="Longer" testId="sound" />
        <ToggleCard label="Sound" description="Plays one" checked onChange={() => {}} disabled />
        <ChoiceCard label="View" description="Where the app starts" options={VIEWS} value={view} onChange={setView} info="Longer" testId="choice" />
        <SettingText label="Name" description="What it is" labelTrailing={small} />
        <NumberStepper value={count} onChange={setCount} min={1} max={4} ariaLabel="Agents" testId="stepper" />
        <NumberStepper value={count} onChange={setCount} disabled ariaLabel="Agents" />
      </Case>
      <Case name="fields">
        <Field label="Name" hint="Short"><input className="w-full" data-testid="plain-input" /></Field>
        <Field label="Name" error="Too long"><input className="w-full" /></Field>
        <DisclosureSection title="Advanced" testId="advanced">Inside</DisclosureSection>
        <DisclosureSection title="Advanced" defaultOpen disabled>Inside</DisclosureSection>
        <ExternalLinkButton label="Docs" url="https://example.com" testId="docs" />
        <ExternalLinkButton label="Docs" url="https://example.com" fullWidth />
      </Case>
      <Case name="header-buttons">
        <Row>
          <HeaderActionButton icon={Inbox} onClick={() => setSaid('inbox')} tip="Open the inbox" keys="taskDetail.save" detail="All of it" testId="inbox" />
          <HeaderActionButton icon={Inbox} onClick={() => setSaid('labeled')} tip="Open the inbox" label="Inbox" active />
          <HeaderActionButton icon={Inbox} onClick={() => {}} tip="Open" ariaLabel="Inbox" size="small" disabled disabledReason="Empty" testId="inbox-off" />
          <MaximizeToggleButton isMaximized={checked} onToggle={() => setChecked(!checked)} />
        </Row>
        <MaximizeOnDoubleClick onToggle={() => setSaid('maximize')} className="p-2 bg-surface-raised"><span data-testid="head">Head</span></MaximizeOnDoubleClick>
        <Said>{said}</Said>
      </Case>
      <Case name="footers">
        <DialogFooterActions onCancel={() => {}} submitLabel="Save" onSubmit={() => {}} leading={small} />
        <DialogFooterActions onCancel={() => {}} submitLabel="Save" onSubmit={() => {}} busy />
        <DialogFooterActions onCancel={() => {}} submitLabel="Save" onSubmit={() => {}} disabled disabledReason="Nothing to save" submitTestId="save-off" />
        <PlainFooterActions onCancel={() => {}} onConfirm={() => {}} confirmLabel="Go" />
      </Case>
    </>
  );
}

function Tips() {
  const [log, setLog] = useState('');
  return (
    <Case name="tooltips">
      <Row>
        <Tooltip label="Plain"><button type="button" data-testid="tip-plain" onClick={() => setLog((text) => `${text}p`)}>Plain</button></Tooltip>
        <Tooltip label="Saves" detail="And stays open" keys="taskDetail.save"><button type="button" data-testid="tip-keys">Keys</button></Tooltip>
        <Tooltip label="PR #12" destination="https://example.com/12" rows={[{ id: 'a', label: 'Open here', keys: ['Click'] }, { id: 'b', label: 'Open there', keys: ['Ctrl', 'Click'] }]}><button type="button" data-testid="tip-rows">Rows</button></Tooltip>
        <Tooltip label="Rich" header={{ icon: small, title: 'Usage' }} content={<div className="p-2">Content</div>} footer={<span>Foot</span>}><button type="button" data-testid="tip-rich">Rich</button></Tooltip>
        <Tooltip label="Noted" note="Sign in first" icon={small}><button type="button" data-testid="tip-note">Note</button></Tooltip>
        <Tooltip label="Never" enabled={false}><button type="button" data-testid="tip-off">Off</button></Tooltip>
        <Tooltip label="Outer"><span className="p-2 bg-surface-raised" data-testid="tip-outer">Around <Tooltip label="Inner"><button type="button" aria-label="Named" data-testid="tip-inner">in</button></Tooltip></span></Tooltip>
      </Row>
      <Said>{log}</Said>
    </Case>
  );
}

function Menus() {
  const [said, setSaid] = useState('');
  const [isOn, setIsOn] = useState(true);
  const [column, setColumn] = useState('review');
  const [glyph, setGlyph] = useState('one');
  const [picked, setPicked] = useState(() => new Set(['b']));
  const [search, setSearch] = useState('');
  const [priorities, setPriorities] = useState(() => new Set([2]));
  const [labels, setLabels] = useState(() => new Set<string>());
  const [projects, setProjects] = useState<string[]>(['a']);
  const [variable, setVariable] = useState('');
  function flip<Value>(set: Set<Value>, value: Value): Set<Value> {
    const next = new Set(set);
    if (!next.delete(value)) next.add(value);
    return next;
  }
  return (
    <>
      <Case name="kebab">
        <KebabMenu triggerTestId="kebab" menuTestId="kebab-menu">
          {(close) => (
            <>
              <KebabMenuItem icon={<Pencil size={14} />} label="Rename" onClick={() => { setSaid('rename'); close(); }} data-testid="kebab-rename" />
              <KebabMenuItem icon={small} label="Archive" onClick={() => {}} disabled disabledReason="Still running" data-testid="kebab-archive" />
              <KebabMenuCheckItem label="Compact" checked={isOn} onChange={() => setIsOn(!isOn)} data-testid="kebab-check" />
              <KebabMenuDivider />
              <KebabMenuItem icon={<Trash2 size={14} />} label="Delete" onClick={() => { setSaid('delete'); close(); }} destructive data-testid="kebab-delete" />
            </>
          )}
        </KebabMenu>
        <Said>{said}</Said>
      </Case>
      <Case name="pickers" width={320}>
        <ColumnPicker
          value={column}
          onChange={setColumn}
          leadingOption={{ value: '', label: 'Any column' }}
          columns={[
            { value: 'todo', name: 'To Do', color: '#6b7280', icon: null, role: 'todo' },
            { value: 'review', name: 'Review', color: '#f97316', icon: 'eye', role: null },
            { value: 'plain', name: 'Plain', color: '#22c55e', icon: null, role: null },
          ]}
          testId="column"
          ariaLabel="Column"
        />
        <GlyphPicker
          value={glyph}
          onChange={setGlyph}
          choices={[
            { value: 'none', label: 'Nothing', glyph: null, dividerAfter: true },
            { value: 'one', label: 'One', glyph: small },
            { value: 'two', label: 'Two', glyph: small },
          ]}
          testId="glyph"
          ariaLabel="Glyph"
          glyphSlotWidth={16}
        />
        <Said>{`${column} ${glyph}`}</Said>
      </Case>
      <Case name="multi-select">
        <MultiSelectDropdown label="Status" options={['a', 'b', 'c']} selected={picked} onToggle={(value) => setPicked(flip(picked, value))} onClear={() => setPicked(new Set())} align="left" />
        <Said>{[...picked].join(' ')}</Said>
      </Case>
      <Case name="toolbar">
        <div className={TOOLBAR_ROW_CLASS} style={{ display: 'flex', gap: 8 }}>
          <ToolbarSearchFilter
            searchValue={search}
            onSearchChange={setSearch}
            searchPlaceholder="Search tasks"
            searchTestId="search"
            searchClearTestId="search-clear"
            filterTestId="filter"
            priorities={PRIORITIES}
            priorityFilters={priorities}
            onTogglePriority={(index) => setPriorities(flip(priorities, index))}
            allLabels={ALL_LABELS}
            labelColors={LABEL_COLORS}
            labelFilters={labels}
            onToggleLabel={(label) => setLabels(flip(labels, label))}
            onClearFilters={() => { setPriorities(new Set()); setLabels(new Set()); }}
            filterCollapse={TOOLBAR_COLLAPSE.filterControl}
          />
        </div>
        <Said>{`${search} ${[...priorities].join(',')} ${[...labels].join(',')}`}</Said>
      </Case>
      <Case name="projects" width={320}>
        <ProjectsPicker
          projects={[
            { id: 'a', name: 'Alpha', lastActivityMs: 1000, count: 3, countTip: 'Three tasks' },
            { id: 'b', name: 'Beta', lastActivityMs: 3000 },
            { id: 'c', name: 'Gamma', lastActivityMs: null },
            { id: 'd', name: 'Delta', lastActivityMs: 2000 },
          ]}
          openProjectId="d"
          selectedIds={projects}
          onChange={setProjects}
          isSelectable={(project) => project.id !== 'c'}
          unselectableLabel="Not here"
          unselectableTip="It is on another computer"
          testIdPrefix="projects"
        />
        <Said>{projects.join(' ')}</Said>
      </Case>
      <Case name="variables">
        <TemplateVariablePicker onInsert={setVariable} variables={SHORTCUT_TEMPLATE_VARS} testId="variable" />
        <Said>{variable}</Said>
      </Case>
    </>
  );
}

function issue(number: number, tracker: TaskIssueLink['tracker'], title: string | null): TaskIssueLink {
  return { url: `https://example.com/issues/${number}`, tracker, issue_id: `${number}`, display_id: `#${number}`, repository: 'owner/repo', title };
}
const ONE_ISSUE = [issue(12, 'github', 'It breaks')];
const TWO_ISSUES = [...ONE_ISSUE, issue(13, 'jira', null)];
const PULL = 'https://github.com/owner/repo/pull/12';

function Links() {
  const [said, setSaid] = useState('');
  return (
    <>
      <Case name="issues">
        <Row>
          <IssueChip task={{ id: 't', issue_links: ONE_ISSUE }} variant="card" testId="issue-one" />
          <IssueChip task={{ id: 't', issue_links: TWO_ISSUES }} variant="card" testId="issue-card" />
          <IssueChip task={{ id: 't', issue_links: TWO_ISSUES }} variant="header" onEdit={() => setSaid('edit')} testId="issue-header" />
          <IssueChip task={{ id: 't', issue_links: ONE_ISSUE }} variant="metric" testId="issue-metric" />
        </Row>
        <Said>{said}</Said>
      </Case>
      <Case name="pull-requests">
        <Row>
          <PrLink prUrl={PULL} prNumber={12} prState="open" prMergeReadiness="ready" testId="pr-ready" />
          <PrLink prUrl={PULL} prNumber={12} prState="open" prMergeReadiness="running" testId="pr-running" />
          <PrLink prUrl={PULL} prNumber={null} prState={null} testId="pr-unknown" />
          <PrOpenButton prUrl={PULL} prNumber={12} prState="merged" testId="pr-open" />
        </Row>
        {[300, 110, 70].map((width) => (
          <div key={width} style={{ display: 'flex', width }}>
            <PrLink prUrl={PULL} prNumber={12} prState="open" prMergeReadiness="failing" variant="card" cardRow="full" testId={`pr-card-${width}`} />
          </div>
        ))}
        <div style={{ display: 'flex', width: 240, gap: 4 }}>
          <PrLink prUrl={PULL} prNumber={12} prState="draft" variant="card" testId="pr-share" />
          <IssueChip task={{ id: 't', issue_links: ONE_ISSUE }} variant="card" testId="issue-share" />
        </div>
      </Case>
    </>
  );
}

const CONFIG_HOSTS = [
  { alias: 'build-box', hostName: 'build.example.com', user: 'dev' },
  { alias: 'gpu-rig', hostName: 'gpu.example.com', user: null },
];

function TextFields() {
  const [labels, setLabels] = useState(['bug']);
  const [host, setHost] = useState('');
  const [priority, setPriority] = useState(2);
  const [template, setTemplate] = useState('In {{branchName}} do {{nothing}} now');
  const [line, setLine] = useState('one line');
  const [description, setDescription] = useState('Some **text**');
  const [title, setTitle] = useState('');
  return (
    <>
      <Case name="labels">
        <LabelInput labels={labels} setLabels={setLabels} labelColors={LABEL_COLORS} allExistingLabels={ALL_LABELS} testId="labels" />
        <Said>{labels.join(' ')}</Said>
      </Case>
      <Case name="host">
        <HostAddressInput value={host} onChange={setHost} suggestions={CONFIG_HOSTS} placeholder="user@host" testId="host" />
        <Said>{host}</Said>
      </Case>
      <Case name="priority-labels">
        <PriorityLabelsRow priority={priority} setPriority={setPriority} labels={labels} setLabels={setLabels} testIdPrefix="row" />
        <Said>{String(priority)}</Said>
      </Case>
      <Case name="template">
        <TemplateTextField value={template} onChange={setTemplate} variables={SHORTCUT_TEMPLATE_VARS} testId="template" />
        <TemplateTextField value={line} onChange={setLine} variables={SHORTCUT_TEMPLATE_VARS} testId="template-line" singleLine mono endAdornment={small} />
        <Said>{`${template}|${line}`}</Said>
      </Case>
      <Case name="description">
        <DescriptionEditor value={description} onChange={setDescription} mentionSearchCwd="/work" placeholder="Describe the task" />
        <Row><NameFromPromptButton description={description} onTitle={setTitle} /></Row>
        <Said>{title}</Said>
      </Case>
    </>
  );
}

interface Person { id: string; name: string; amount: number | null }
const PEOPLE: Person[] = [
  { id: 'a', name: 'Beta', amount: 20 },
  { id: 'b', name: 'alpha', amount: null },
  { id: 'c', name: 'Gamma', amount: 100 },
];
const MANY: Person[] = Array.from({ length: 500 }, (_, index) => ({ id: `row-${index}`, name: `Person ${index}`, amount: (index * 37) % 101 }));
const COLUMNS: DataTableColumn<Person>[] = [
  { key: 'name', label: 'Name', width: 'w-[60%]', sortValue: (row) => row.name, render: (row) => row.name, headerTip: 'Who it is' },
  { key: 'amount', label: 'Amount', align: 'right', sortValue: (row) => row.amount, render: (row) => (row.amount === null ? '-' : String(row.amount)) },
];

function SortableTable() {
  const [rows, setRows] = useState(PEOPLE);
  const [held, setHeld] = useState('');
  const [said, setSaid] = useState('');
  const sensors = useSensors(
    useSensor(PointerSensor, { activationConstraint: { distance: 5 } }),
    useSensor(IntentKeyboardSensor, { coordinateGetter: sortableKeyboardCoordinates }),
  );
  const drop = ({ active, over }: DragEndEvent) => {
    setHeld('');
    const place = (id: unknown) => rows.findIndex((row) => row.id === id);
    if (over && over.id !== active.id) setRows(arrayMove(rows, place(active.id), place(over.id)));
  };
  return (
    <Case name="sortable-table">
      <DndContext
        accessibility={DND_ACCESSIBILITY}
        sensors={sensors}
        collisionDetection={closestCenter}
        onDragStart={({ active }) => setHeld(String(active.id))}
        onDragEnd={drop}
        onDragCancel={() => setHeld('')}
      >
        <SortableContext items={rows.map((row) => row.id)} strategy={verticalListSortingStrategy}>
          <DataTable
            columns={COLUMNS}
            data={rows}
            rowKey={(row) => row.id}
            rowTestId="sortable"
            sortableEnabled
            onRowClick={(row) => setSaid(row.id)}
          />
        </SortableContext>
        <DragOverlay style={{ pointerEvents: 'none' }}>
          {held ? <div data-testid="held-row">{rows.find((row) => row.id === held)?.name}</div> : null}
        </DragOverlay>
      </DndContext>
      <Said>{said}</Said>
    </Case>
  );
}

function Tables() {
  const [said, setSaid] = useState('');
  return (
    <>
      <Case name="table">
        <DataTable
          columns={COLUMNS}
          columnGroups={[{ label: '', span: 1 }, { label: 'Numbers', span: 1, icon: small }]}
          data={PEOPLE}
          rowKey={(row) => row.id}
          rowTestId="person"
          defaultSortKey="amount"
          onRowClick={(row) => setSaid(row.id)}
          onRowDoubleClick={(row) => setSaid(`${row.id} twice`)}
        />
        <DataTable columns={COLUMNS} data={[]} rowKey={(row) => row.id} emptyMessage="Nobody" />
        <Said>{said}</Said>
      </Case>
      <Case name="long-table">
        <div style={{ height: 240, overflowY: 'auto', display: 'flex', flexDirection: 'column' }} data-testid="long-table">
          <DataTable columns={COLUMNS} data={MANY} rowKey={(row) => row.id} rowTestId="many" virtualized />
        </div>
      </Case>
      <SortableTable />
    </>
  );
}

const PIXEL = 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==';

function Broken({ isBroken }: { isBroken: boolean }): ReactNode {
  if (isBroken) throw new Error('It broke');
  return <span>Whole</span>;
}

function Dialogs() {
  const [open, setOpen] = useState('');
  const [said, setSaid] = useState('');
  const [text, setText] = useState('');
  const [broken, setBroken] = useState(false);
  const saves = useRef(0);
  const close = () => setOpen('');
  const [attachments, setAttachments] = useState([
    { id: 'one', filename: 'picture.png', media_type: 'image/png', previewUrl: PIXEL },
    { id: 'two', filename: 'a rather long name of a file.pdf', media_type: 'application/pdf' },
  ]);
  return (
    <>
      <Case name="attachments">
        <AttachmentChipStrip attachments={attachments} onOpen={(file) => setSaid(file.id)} onRemove={(id) => setAttachments(attachments.filter((file) => file.id !== id))} />
        <AttachmentChipStrip attachments={attachments} onOpen={() => {}} testId="read-only" />
      </Case>
      <Pictures />
      <Case name="boundaries">
        <button type="button" data-testid="break" onClick={() => setBroken(true)}>Break</button>
        <PanelErrorBoundary panel="panel" label="The panel" onDismiss={() => setSaid('dismissed')}><Broken isBroken={broken} /></PanelErrorBoundary>
      </Case>
      <Case name="dialogs">
        <Row>
          {['base', 'confirm', 'danger', 'app-error', 'restart'].map((name) => (
            <button key={name} type="button" data-testid={`open-${name}`} onClick={() => setOpen(name)}>{name}</button>
          ))}
        </Row>
        <Said>{said}</Said>
        {open === 'base' && (
          <BaseDialog
            onClose={() => { setSaid('closed'); close(); }}
            title="A dialog"
            subtitle="And what it is"
            icon={small}
            trapFocus
            testId="base"
            save={{ onSave: () => { saves.current += 1; setSaid(`saved ${saves.current} ${text}`); } }}
            footer={<DialogFooterActions onCancel={close} submitLabel="Save" onSubmit={() => setSaid('submitted')} />}
          >
            <input data-testid="base-input" data-initial-focus value={text} onChange={(event) => setText(event.target.value)} />
            <LabelInput labels={['bug']} setLabels={() => {}} labelColors={LABEL_COLORS} allExistingLabels={ALL_LABELS} testId="dialog-labels" />
          </BaseDialog>
        )}
        {open === 'confirm' && (
          <ConfirmDialog
            title="Go on?"
            message="It takes a while."
            confirmLabel="Go on"
            showDontAskAgain
            testId="confirm"
            secondaryAction={{ label: 'Later', onClick: () => { setSaid('later'); close(); }, testId: 'later' }}
            onConfirm={(dontAsk) => { setSaid(`yes ${dontAsk}`); close(); }}
            onCancel={() => { setSaid('no'); close(); }}
          />
        )}
        {open === 'danger' && (
          <ConfirmDialog title="Delete it?" message={<b>It is gone then.</b>} variant="danger" confirmIcon={<Trash2 size={14} />} onConfirm={() => { setSaid('deleted'); close(); }} onCancel={() => { setSaid('kept'); close(); }} />
        )}
        {open === 'app-error' && <ErrorBoundary><Broken isBroken /></ErrorBoundary>}
        {open === 'restart' && <RootRestartFailure error={new Error('It broke')} />}
      </Case>
    </>
  );
}

function Gallery() {
  return (
    <main data-gallery style={{ height: '100vh', overflowY: 'auto' }}>
      <Marks />
      <Controls />
      <Tips />
      <Menus />
      <Links />
      <TextFields />
      <Tables />
      <Dialogs />
    </main>
  );
}

window.electronAPI.projects.searchEntries = async ({ query }) => ({
  entries: FILES.filter((path) => path.includes(query)).map((path) => ({ path, kind: 'file' as const })),
  truncated: false,
});
const agentList = await window.electronAPI.agents.list();
useConfigStore.setState((state) => ({
  agentList,
  config: { ...state.config, backlog: { ...state.config.backlog, labelColors: LABEL_COLORS } },
  globalConfig: { ...state.globalConfig, automation: { agent: 'claude', model: 'sonnet' } },
}));
const theme = new URLSearchParams(location.search).get('theme') ?? 'night';
document.documentElement.className = `theme-${theme}`;
await activateLocale('en');
createRoot(document.getElementById('root')!).render(<I18nProvider i18n={i18n}><Gallery /></I18nProvider>);
