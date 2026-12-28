import type { I18n } from '@lingui/core';
import * as names from '../../../../../src/shared/command-terminal/command-terminal-name';
import * as rail from '../../../../../src/shared/command-terminal/command-terminal-rail';
import { constant, each, pairs } from './helpers';

// Stands for a language: German, whose catalog has these two texts.
const german = (message: Parameters<I18n['_']>[0], values?: Record<string, unknown>) => {
  const { values: own } = typeof message === 'string' ? {} : message;
  const number = { ...own, ...values }.slotNumber;
  return number === undefined ? 'Befehlsterminal' : `Befehlsterminal ${number}`;
};

const slots = [null, undefined, '', 'slot-1', 'slot-4', 'slot-5', 'slot-0', 'slot-01', 'slot-12', 'slot-', 'slot-a', 'Slot-1', 'slot-1 ', 'slot-٤', 'slot-1\n', 'slot-99999999999999999999'];

export default {
  'command-terminal-constants': constant({
    max: names.MAX_COMMAND_TERMINALS,
    slotTaken: names.COMMAND_TERMINAL_SLOT_TAKEN_ERROR_NAME,
    nameLength: names.COMMAND_TERMINAL_NAME_MAX_LENGTH,
    slots: [1, 2, 3, 4].map(names.commandTerminalSlotId),
    rail: [rail.COMMAND_RAIL_DEFAULT_WIDTH_PX, rail.COMMAND_RAIL_MIN_WIDTH_PX, rail.COMMAND_RAIL_MAX_WIDTH_PX, rail.COMMAND_RAIL_COLLAPSED_WIDTH_PX],
  }),
  'command-terminal-slots': {
    call: (slot: string | null | undefined) => [names.commandTerminalSlotNumber(slot), names.isCommandTerminalSlotId(slot ?? ''), names.commandTerminalTitle(slot)],
    inputs: each(slots),
  },
  'command-terminal-display-name': {
    call: (label: string | null | undefined, slot: string | null) => names.commandTerminalDisplayName(label, slot),
    inputs: pairs([null, undefined, '', '  ', '\uFEFF', ' Build ', '\u0085'], [null, 'slot-2']),
  },
  'normalize-command-terminal-name': {
    call: (raw: string | null | undefined, slot: string | null) => names.normalizeCommandTerminalName(raw, slot),
    inputs: pairs(
      [null, undefined, '', ' \n\t', ' my \r\n  build ', 'Command Terminal', 'Command Terminal 2', 'Command  Terminal 2 ', 'command terminal', 'x'.repeat(64), 'x'.repeat(65), `${'x'.repeat(63)}🚀`,
        `${'x'.repeat(62)}🚀y`, `${'x'.repeat(63)} y`, '🚀'.repeat(40), `a\u00A0\u2003b\uFEFFc\u0085d`],
      [null, 'slot-2'],
    ),
  },
  'normalize-command-terminal-name-german': {
    call: (raw: string, slot: string | null) => names.normalizeCommandTerminalName(raw, slot, german),
    inputs: pairs(['Befehlsterminal', 'Befehlsterminal 2', 'Command Terminal 2', 'Command Terminal 3'], [null, 'slot-2']),
  },
  'command-terminal-history-name': {
    call: (label: string | null, firstPrompt: string | null) => names.commandTerminalHistoryName({ label, firstPrompt }),
    inputs: pairs([null, '', 'Build'], [null, 'fix it']),
  },
  'saved-rail-width': {
    call: rail.savedRailWidth,
    inputs: each([undefined, null, '300', true, {}, 0, -5, 199.4, 199.5, 200, 250.5, 250.49, 399.5, 400, 401, 1e9]),
  },
  'resolve-rail-width': {
    call: (width: number, collapsed: boolean, rowWidth: number, terminalFloorWidth: number) => rail.resolveRailWidth({ saved: { width, collapsed }, rowWidth, terminalFloorWidth }),
    inputs: [
      [300, true, 1000, 400], [300, false, 0, 400], [300, false, -1, 400], [300, false, 1000, 400], [300, false, 650.9, 400], [300, false, 500, 400], [500, false, 2000, 400], [100, false, 2000, 400], [300, false, 100, 400],
    ],
  },
};
