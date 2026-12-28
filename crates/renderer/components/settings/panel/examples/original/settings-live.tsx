/**
 * The original of `examples/pages/settings_live.rs`: the controls of the settings with something behind them. What
 * they save shows in `data-saved` of the page's element.
 */
import { useState } from 'react';
import type { DragEndEvent } from '@dnd-kit/core';
import { DndContext, PointerSensor, closestCenter, useSensor, useSensors } from '@dnd-kit/core';
import { SortableContext, arrayMove, verticalListSortingStrategy } from '@dnd-kit/sortable';
import { Bell } from 'lucide-react';
import { HotkeyRow } from '../../../../../../../src/renderer/components/settings/keybindings/HotkeyRow';
import { IconSquareButton, SavedItemRow, SavedListFooter } from '../../../../../../../src/renderer/components/settings/saved-list';
import { CardChoiceRow, CardGroupTile, CardRow, CardTile, CardToggleRow, SettingsCard } from '../../../../../../../src/renderer/components/settings/settings-card';
import { SettingsEditorDialog } from '../../../../../../../src/renderer/components/settings/SettingsEditorDialog';
import { Select, SettingTextInput } from '../../../../../../../src/renderer/components/settings/shared';
import { DND_ACCESSIBILITY } from '../../../../../../../src/renderer/utils/dnd-accessibility';
import { KEYBINDINGS } from '../../../../../../../src/shared/keybindings/keybindings';

const bell = <Bell size={16} />;

/** Writes down that a control saved something. */
function save(what: string): void {
  const root = document.documentElement;
  root.setAttribute('data-saved', `${root.getAttribute('data-saved') ?? ''}[${what}]`);
}

function Items() {
  const [names, setNames] = useState(['Review', 'Fix', 'Test']);
  const [open, setOpen] = useState<string | null>(null);
  const sensors = useSensors(useSensor(PointerSensor, { activationConstraint: { distance: 5 } }));
  const drop = ({ active, over }: DragEndEvent) => {
    if (!over || active.id === over.id) return;
    const moved = arrayMove(names, names.indexOf(String(active.id)), names.indexOf(String(over.id)));
    save(moved.join(','));
    setNames(moved);
  };
  return (
    <>
      <DndContext sensors={sensors} collisionDetection={closestCenter} accessibility={DND_ACCESSIBILITY} onDragEnd={drop}>
        <SortableContext items={names} strategy={verticalListSortingStrategy}>
          {names.map((name, index) => (
            <SavedItemRow
              key={name} sortableId={name} name={name} glyph={bell} tag="personal" open={open === name}
              onToggle={() => setOpen(open === name ? null : name)}
              onDuplicate={() => save(`duplicate ${name}`)}
              onRemove={() => { save(`remove ${name}`); setNames(names.filter((kept) => kept !== name)); }}
              testIdPrefix="prompt" testIdSuffix={String(index)}
            >
              <IconSquareButton glyph={bell} selectedIcon="bell" onSelect={(icon) => save(`icon ${icon}`)} testId="icon" />
            </SavedItemRow>
          ))}
        </SortableContext>
      </DndContext>
      <SavedListFooter addLabel="Add" addIcon={bell} onAdd={() => setNames([...names, `New ${names.length}`])} addTestId="add" />
    </>
  );
}

function Shortcut({ id }: { id: string }) {
  const [own, setOwn] = useState<string | null>(null);
  const definition = KEYBINDINGS.find((entry) => entry.id === id);
  if (!definition) throw new Error(`no such hotkey: ${id}`);
  return (
    <HotkeyRow
      definition={definition} effective={own ?? definition.defaultCombo} isCustom={own !== null} conflict={false} terminalWarn={false} taken={false}
      onCommit={(combo) => { save(`${id} ${combo}`); setOwn(combo); }}
      onReset={() => { save(`${id} reset`); setOwn(null); }}
    />
  );
}

export function LiveSettings() {
  const [isOn, setIsOn] = useState(true);
  const [wraps, setWraps] = useState(false);
  const [group, setGroup] = useState(false);
  const [size, setSize] = useState('one');
  const [pick, setPick] = useState('b');
  const [branch, setBranch] = useState('main');
  const [edits, setEdits] = useState(false);
  const [guide, setGuide] = useState('Text');
  const [draft, setDraft] = useState('');
  return (
    <div className="h-screen overflow-y-auto bg-surface p-4" data-live="true">
      <div className="space-y-4" style={{ width: 600 }}>
        <SettingsCard icon={bell} label="Branch" checked={isOn} onChange={(value) => { save(`card ${value}`); setIsOn(value); }} testId="branch-card">
          <CardRow label="Base" description="Where it starts">
            <SettingTextInput value={branch} onCommit={(value) => { save(`branch ${value}`); setBranch(value); }} testId="branch" ariaLabel="Base branch" />
          </CardRow>
        </SettingsCard>
        <SettingsCard icon={bell} label="Look" info="More of it">
          <CardRow label="Pick" description="One of two">
            <Select value={pick} onChange={(event) => { save(`pick ${event.target.value}`); setPick(event.target.value); }} data-testid="pick">
              <option value="a">A</option>
              <option value="b">B</option>
            </Select>
          </CardRow>
          <CardChoiceRow
            label="Size" description="How big" options={[{ value: 'one', label: 'One' }, { value: 'two', label: 'Two' }]} value={size}
            onChange={(value) => { save(`size ${value}`); setSize(value); }} testId="size"
          />
          <CardToggleRow label="Wrap" description="Long lines" checked={wraps} onChange={(value) => { save(`wrap ${value}`); setWraps(value); }} />
          <CardGroupTile label="Tasks" count={2} open={group} onToggle={() => setGroup(!group)} testId="group"><p>Inside</p></CardGroupTile>
        </SettingsCard>
        <SettingsCard icon={bell} label="Prompts"><Items /></SettingsCard>
        <SettingsCard icon={bell} label="Hotkeys">
          <Shortcut id="settings.toggle" />
          <Shortcut id="stats.toggle" />
        </SettingsCard>
        <CardTile><button data-testid="edit" onClick={() => { setDraft(guide); setEdits(true); }}>Edit</button></CardTile>
        {edits && (
          <SettingsEditorDialog
            title="Guide" icon={bell} discardMessage="It is lost." dirty={draft !== guide}
            onSave={() => { save(`guide ${draft}`); setGuide(draft); }} onClose={() => { save('closed'); setEdits(false); }} testId="guide"
          >
            <textarea data-testid="guide-text" value={draft} onChange={(event) => setDraft(event.target.value)} />
          </SettingsEditorDialog>
        )}
      </div>
    </div>
  );
}
