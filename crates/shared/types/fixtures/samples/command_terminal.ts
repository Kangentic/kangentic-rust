import type { CommandTerminalRailState } from '../../../../../src/shared/command-terminal/command-terminal-rail';
import type { CommandTerminalHistoryEntry, CommandTerminalHistorySearchHit, CommandTerminalHistorySearchResult, CommandTerminalPanelGeometry, CommandTerminalPanelPlaces, CommandTerminalPanelShape } from '../../../../../src/shared/types';

export const samples = {
  CommandTerminalPanelGeometry: [
    { x: 1.5, y: 1.5, w: 1.5, h: 1.5, maximized: true },
    { x: 0, y: 0, w: 0, h: 0, maximized: false },
  ] satisfies CommandTerminalPanelGeometry[],
  CommandTerminalPanelPlaces: [
    { one: { x: 1.5, y: 1.5, w: 1.5, h: 1.5, maximized: true } },
    {},
  ] satisfies CommandTerminalPanelPlaces[],
  CommandTerminalHistoryEntry: [
    { agentSessionId: 'text 2', label: 'text 3', firstPrompt: 'text 4', agentName: 'text 5', endedAt: 'text 6' },
    { agentSessionId: 'text 7', label: null, firstPrompt: null, agentName: 'text 8', endedAt: 'text 9' },
  ] satisfies CommandTerminalHistoryEntry[],
  CommandTerminalHistorySearchHit: [
    { agentSessionId: 'text 0', snippet: 'text 1', matchStart: 1.5, matchEnd: 1.5 },
    { agentSessionId: 'text 2', snippet: 'text 3', matchStart: 0, matchEnd: 0 },
  ] satisfies CommandTerminalHistorySearchHit[],
  CommandTerminalHistorySearchResult: [
    { indexingOff: true, hits: [{ agentSessionId: 'text 4', snippet: 'text 5', matchStart: 1.5, matchEnd: 1.5 }] },
    { indexingOff: false, hits: [] },
  ] satisfies CommandTerminalHistorySearchResult[],
  CommandTerminalRailState: [
    { width: 1.5, collapsed: true },
    { width: 0, collapsed: false },
  ] satisfies CommandTerminalRailState[],
};

export const values = {
  CommandTerminalPanelShape: Object.keys({ one: true, two: true, grid: true } satisfies Record<CommandTerminalPanelShape, true>),
};
