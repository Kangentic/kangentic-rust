// What the settings are made of, each piece in its states. `examples/pages/settings_pieces.rs` has the same list.
import { DndContext } from '@dnd-kit/core';
import { SortableContext } from '@dnd-kit/sortable';
import { Bell } from 'lucide-react';
import type { ReactElement } from 'react';
import { HotkeyRow } from '../../../../../../../src/renderer/components/settings/keybindings/HotkeyRow';
import { KeyCaptureInput } from '../../../../../../../src/renderer/components/settings/keybindings/KeyCaptureInput';
import { KeyCombo } from '../../../../../../../src/renderer/components/settings/keybindings/KeyCombo';
import { OsHotkeyBanner } from '../../../../../../../src/renderer/components/settings/keybindings/OsHotkeyBanner';
import { IconSquareButton, SavedItemRow, SavedListFooter } from '../../../../../../../src/renderer/components/settings/saved-list';
import type { SavedItemTag } from '../../../../../../../src/renderer/components/settings/saved-list';
import {
  CardAddRow, CardChoiceRow, CardGroupTile, CardLinkRow, CardRow, CardSourceList, CardStatusRow, CardTableHeads, CardTableRow, CardTile, CardToggleRow, SettingsCard,
} from '../../../../../../../src/renderer/components/settings/settings-card';
import { SettingsEditorDialog } from '../../../../../../../src/renderer/components/settings/SettingsEditorDialog';
import { SettingsSearchProvider } from '../../../../../../../src/renderer/components/settings/settings-search';
import { NoSearchResults, ReportedError, Select, SettingTextInput, ToggleSwitch } from '../../../../../../../src/renderer/components/settings/shared';
import { KEYBINDINGS } from '../../../../../../../src/shared/keybindings/keybindings';
import { DND_ACCESSIBILITY } from '../../../../../../../src/renderer/utils/dnd-accessibility';

const nothing = () => {};
const bell = <Bell size={16} />;
const choices = [{ value: 'one', label: 'One' }, { value: 'two', label: 'Two' }];

const hotkey = (id: string, changes: { effective?: string; isCustom?: boolean; conflict?: boolean; terminalWarn?: boolean; taken?: boolean } = {}) => {
  const definition = KEYBINDINGS.find((entry) => entry.id === id);
  if (!definition) throw new Error(`no such hotkey: ${id}`);
  return (
    <HotkeyRow definition={definition} effective={definition.defaultCombo} isCustom={false} conflict={false} terminalWarn={false} taken={false} onCommit={nothing} onReset={nothing} {...changes} />
  );
};
const saved = (name: string, tag: SavedItemTag, changes: { open?: boolean; disabled?: boolean; unsaved?: boolean } = {}) => (
  <DndContext accessibility={DND_ACCESSIBILITY}>
    <SortableContext items={['first']}>
      <SavedItemRow sortableId="first" name={name} namePlaceholder="New prompt" glyph={bell} tag={tag} open={false} onToggle={nothing} onDuplicate={nothing} onRemove={nothing} testIdPrefix="prompt" testIdSuffix="0" {...changes}>
        <p>Its fields</p>
      </SavedItemRow>
    </SortableContext>
  </DndContext>
);
const search = (id: string, children: ReactElement) => (
  <SettingsSearchProvider query="font" matchingIds={new Set([id])}>{children}</SettingsSearchProvider>
);

export const PIECES: Record<string, ReactElement> = {
  'card': <SettingsCard icon={bell} label="Sounds" />,
  'card with all': (
    <SettingsCard icon={bell} label="Sounds" description="Plays one." searchId="sounds" info="More of it" requirement="Needs a speaker" tag="Beta" headerAction={<b>Go</b>} titleAdornment={<i>new</i>}>
      <CardTile className="flex" testId="tile">Inside</CardTile>
    </SettingsCard>
  ),
  'card with a switch': <SettingsCard icon={bell} label="Sounds" searchId="sounds" checked onChange={nothing} headerAction={<b>Go</b>} testId="own"><p>Inside</p></SettingsCard>,
  'card with a switch that is off': <SettingsCard icon={bell} label="Sounds" checked={false} onChange={nothing} />,
  'card that waits': <SettingsCard icon={bell} label="Sounds" placeholder />,
  'card found by a setting in it': search('b', <SettingsCard icon={bell} label="Sounds" searchId="a" searchIds={['b']} />),
  'card that is not found': search('c', <SettingsCard icon={bell} label="Sounds" searchId="a" searchIds={['b']} />),
  'add row': <CardAddRow onClick={nothing} testId="add">Add one</CardAddRow>,
  'add row that is off': <CardAddRow onClick={nothing} disabled>Add one</CardAddRow>,
  'group open': <CardGroupTile label="Tasks" count={12} open onToggle={nothing} testId="group"><p>Inside</p></CardGroupTile>,
  'group shut': <CardGroupTile label="Tasks" count={0} open={false} onToggle={nothing}><p>Inside</p></CardGroupTile>,
  'status': <CardStatusRow label="Model" value="Not there" testId="model" />,
  'status ready': <CardStatusRow label="Model" value="Ready" tone="ready" percent={100} progressLabel="Loading" testId="model" valueTestId="own" />,
  'status caution': <CardStatusRow label="Model" value="Slow" tone="caution" percent={33.4} />,
  'status failure': <CardStatusRow label="Model" value="Gone" tone="failure" percent={-3} />,
  'one link': <CardLinkRow label="Read" links={[{ label: 'Docs', href: 'https://example.com/docs' }]} onOpen={nothing} testId="links" />,
  'two links': <CardLinkRow label="Read" links={[{ label: 'Docs', href: 'https://example.com/docs' }, { label: 'Terms', href: 'https://example.com/terms' }]} onOpen={nothing} />,
  'sources': (
    <CardSourceList
      testId="sources"
      lines={[
        { label: 'Tasks', info: 'What it reads', value: '12 found', testId: 'tasks' },
        { label: 'Commits', value: 'Done', tone: 'ready', toggle: { checked: true, onChange: nothing, testId: 'commits-toggle' }, testId: 'commits' },
        { label: 'Files', value: 'Off', tone: 'muted', toggle: { checked: false, onChange: nothing } },
        { label: 'Pages', value: '3 left', tone: 'caution', problem: '2 failed', percent: 66.6, progressLabel: 'Pages' },
        { label: 'Mails', tone: 'caution', problem: '2 failed' },
        { label: 'Calls', value: '5 left', tone: 'caution' },
        { label: 'Chats', value: '1', tone: 'caution', problem: 'x', percent: 4, requirement: 'Needs an index' },
      ]}
    />
  ),
  'sources to read': <CardSourceList readOnly lines={[{ label: 'Tasks', value: '12 found' }, { label: 'Files', toggle: { checked: false, onChange: nothing } }]} />,
  'row': <CardRow label="Shell" description="Which one" searchId="shell"><input type="text" /></CardRow>,
  'row in one line': <CardRow label="Shell" description="Which one" labelTrailing={<i>new</i>} trailing={<b>Go</b>} inline><u>Pick</u></CardRow>,
  'row that is not found': search('font', <CardRow label="Shell" description="Which one" searchId="shell"><u>Pick</u></CardRow>),
  'table heads': <CardTableHeads label="Event" switchColumns={['Desktop', 'Toast']} side="Sound" />,
  'table row': <CardTableRow label="Crash" description="When it ends" searchId="crash" switches={[<b key="a">1</b>, <b key="b">2</b>]} side={<u>None</u>} footer={<p>Below</p>} />,
  'choice': <CardChoiceRow label="Size" description="How big" searchId="size" options={choices} value="two" onChange={nothing} testId="size-choice" />,
  'choice with its words': <CardChoiceRow label="Size" description="How big" inlineDescription options={choices} value="one" onChange={nothing}><p>Below</p></CardChoiceRow>,
  'toggle': <CardToggleRow label="Wrap" description="Long lines" searchId="wrap" checked onChange={nothing} />,
  'toggle with its words': <CardToggleRow label="Wrap" description="Long lines" checked={false} onChange={nothing} inlineDescription nested labelTrailing={<i>new</i>} />,
  'toggle that is off': <CardToggleRow label="Wrap" description="Long lines" checked onChange={nothing} disabled />,
  'toggle with a line': <CardToggleRow label="Wrap" description="Long lines" searchId="wrap" checked onChange={nothing} attached={{ label: 'At', searchId: 'at', control: <u>80</u> }} />,
  'toggle with a line, further in': <CardToggleRow label="Wrap" description="Long lines" checked onChange={nothing} nested disabled attached={{ label: 'At', control: <u>80</u> }} />,
  'toggle found by its line': search('at', <CardToggleRow label="Wrap" description="Long lines" searchId="wrap" checked onChange={nothing} attached={{ label: 'At', searchId: 'at', control: <u>80</u> }} />),
  'hotkey': hotkey('settings.toggle'),
  'hotkey of the user': hotkey('settings.toggle', { effective: 'Mouse:Middle+Mouse:Back', isCustom: true }),
  'hotkey in conflict': hotkey('settings.toggle', { isCustom: true, conflict: true, taken: true, terminalWarn: true }),
  'hotkey of another app': hotkey('stats.toggle', { isCustom: true, taken: true, terminalWarn: true }),
  'hotkey the terminal takes': hotkey('stats.toggle', { effective: '', isCustom: true, terminalWarn: true }),
  'hotkey that stays': hotkey('description.bold'),
  'no combo': <KeyCombo combo="" />,
  'combo with an arrow': <KeyCombo combo="Mod+Alt+ArrowLeft" />,
  'capture': <KeyCaptureInput combo="Mod+K" onCommit={nothing} />,
  'banner': <OsHotkeyBanner />,
  'banner with all': <OsHotkeyBanner action={<b>Reset</b>} status={<p>2 taken</p>} />,
  'saved item': saved('Review', 'built-in'),
  'saved item, open': saved('', 'team', { open: true }),
  'saved item, new': saved('Review', 'personal', { unsaved: true }),
  'saved item, off': saved('Review', 'personal', { disabled: true }),
  'icon button': <IconSquareButton glyph={bell} selectedIcon="bell" onSelect={nothing} testId="icon" />,
  'list footer': <SavedListFooter addLabel="Add" addIcon={bell} onAdd={nothing} addTestId="add" />,
  'list footer with two': <SavedListFooter addLabel="Add" addIcon={bell} onAdd={nothing} addTestId="add" disabled secondary={<b>Presets</b>} />,
  'editor': <SettingsEditorDialog title="Guide" icon={bell} discardMessage="It is lost." dirty onSave={nothing} onClose={nothing} testId="guide"><textarea defaultValue="Text" /></SettingsEditorDialog>,
  'select': <Select value="b" onChange={nothing} data-testid="pick"><option value="a">A</option><option value="b">B</option></Select>,
  'select with an icon': <Select value="a" onChange={nothing} disabled className="own" leadingIcon={bell} chevronSize={14} chevronClassName="right-2" wrapperClassName="w-40"><option value="a">A</option></Select>,
  'switch': <ToggleSwitch checked onChange={nothing} ariaLabel="Wrap" testId="wrap" />,
  'switch that is off': <ToggleSwitch checked={false} onChange={nothing} disabled tip="Why" disabledReason="Not now" readOnly />,
  'text field': <SettingTextInput value="main" onCommit={nothing} placeholder="Branch" ariaLabel="Base branch" testId="branch" className="font-mono" />,
  'password field': <SettingTextInput value="" onCommit={nothing} type="password" disabled />,
  'reported error': <ReportedError error="could not start" testId="why" />,
  'nothing found': <NoSearchResults query="zzz" />,
};

export const settingsPieces = (drawn: (element: ReactElement) => string) => ({
  'settings-pieces': {
    call: (name: string) => drawn(PIECES[name]),
    inputs: Object.keys(PIECES).map((name): [string] => [name]),
  },
});
