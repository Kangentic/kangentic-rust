import type { AgentPermissionEntry, PermissionMode } from '../../../../../src/shared/types';

export const samples = {
  AgentPermissionEntry: [
    { mode: 'auto', label: 'text 8' },
    { mode: 'default', label: 'text 9' },
  ] satisfies AgentPermissionEntry[],
};

export const values = {
  PermissionMode: Object.keys({ default: true, plan: true, acceptEdits: true, dontAsk: true, bypassPermissions: true, auto: true } satisfies Record<PermissionMode, true>),
};
