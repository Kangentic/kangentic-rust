import type { BoardActionConfig, BoardAutomationCondition, BoardAutomationConfig, BoardAutomationFilter, BoardColumnAutomations, BoardColumnConfig, BoardConfig, BoardFilterList, BoardFirstMessageConfig, BoardProfile, BoardProfileEntry, BoardServeConfig, BoardTextMatchCondition, BoardTransitionConfig, ShortcutConfig } from '../../../../../src/shared/types';

export const samples = {
  BoardColumnConfig: [
    { id: 'text 9', name: 'text 0', role: 'done', description: 'text 1', icon: 'text 2', color: 'text 3', autoSpawn: true, permissionMode: 'auto', archived: true, agentOverride: 'text 4', modelOverride: 'text 5', effortOverride: 'text 6', handoffContext: true, sessionTarget: 'isolated', sessionSpawnStrategy: 'always_spawn_new', planApproval: 'manual', maxAgents: 1.5, automations: { firstMessage: { enabled: false, message: 'text 7', filter: { priorities: { with: [], without: [] }, labels: { with: [], without: [] } }, condition: 'text 8' }, onEnter: [{ name: 'text 9', type: 'text 0', enabled: true, filter: { priorities: { with: [], without: [] }, labels: { with: [], without: [] } }, condition: { agent: 'text 1' }, maxRuns: 1.5, finalLine: 'text 2', another: 1 }], onTurnEnd: [{ name: 'text 3', type: 'text 4', enabled: true, filter: { priorities: { with: [], without: [] }, labels: { with: [], without: [] } }, condition: { agent: 'text 5' }, maxRuns: 1.5, finalLine: 'text 6', another: 1 }], onExit: [{ name: 'text 7', type: 'text 8', enabled: true, filter: { priorities: { with: [], without: [] }, labels: { with: [], without: [] } }, condition: { agent: 'text 9' }, maxRuns: 1.5, finalLine: 'text 0', another: 1 }] }, planExitTarget: 'text 1', autoCommand: 'text 2', autoCommandMode: 'deferred' },
    { name: 'text 3' },
    { name: 'text 3', description: null, permissionMode: null, agentOverride: null, modelOverride: null, effortOverride: null, maxAgents: null, autoCommand: null },
  ] satisfies BoardColumnConfig[],
  BoardTextMatch: [
    'text 4',
    'text 5',
    ['text 6'],
    [],
    { from: 'user', patterns: ['text 7'] },
    { from: 'agent', patterns: 'text 8' },
  ] satisfies NonNullable<Extract<BoardAutomationCondition, { "text": unknown }>['text']>[],
  BoardAutomationCondition: [
    { text: { from: 'user', patterns: ['text 9'] }, agent: 'text 0' },
    { text: 'text 1' },
    { agent: 'text 2' },
    { agent: 'text 3' },
  ] satisfies BoardAutomationCondition[],
  BoardAutomationFilter: [
    { priorities: { with: ['text 4'], without: ['text 5'] }, labels: { with: ['text 6'], without: ['text 7'] } },
    {  },
  ] satisfies BoardAutomationFilter[],
  BoardFilterListObject: [
    { with: ['text 8'], without: ['text 9'] },
    {  },
  ] satisfies BoardFilterList[],
  BoardFilterList: [
    ['text 0'],
    [],
    { with: ['text 1'], without: ['text 2'] },
    {  },
  ] satisfies BoardFilterList[],
  BoardTextPatterns: [
    'text 3',
    'text 4',
    ['text 5'],
    [],
  ] satisfies NonNullable<BoardTextMatchCondition['patterns']>[],
  BoardTextMatchCondition: [
    { from: 'user', patterns: ['text 6'] },
    { from: 'agent', patterns: 'text 7' },
  ] satisfies BoardTextMatchCondition[],
  BoardAutomationConfigCondition: [
    'text 8',
    'text 9',
    { agent: 'text 0' },
    { text: 'text 1' },
  ] satisfies NonNullable<BoardAutomationConfig['condition']>[],
  BoardAutomationConfig: [
    { name: 'text 2', type: 'text 3', enabled: true, filter: { priorities: { with: ['text 4'], without: ['text 5'] }, labels: { with: ['text 6'], without: ['text 7'] } }, condition: { agent: 'text 8' }, maxRuns: 1.5, finalLine: 'text 9', another: 1 },
    { name: 'text 0', type: 'text 1' },
  ] satisfies BoardAutomationConfig[],
  BoardFirstMessageConfig: [
    { enabled: false, message: 'text 2', filter: { priorities: { with: ['text 3'], without: ['text 4'] }, labels: { with: ['text 5'], without: ['text 6'] } }, condition: 'text 7' },
    {  },
  ] satisfies BoardFirstMessageConfig[],
  BoardColumnAutomations: [
    { firstMessage: { enabled: false, message: 'text 8', filter: { priorities: { with: ['text 9'], without: ['text 0'] }, labels: { with: ['text 1'], without: ['text 2'] } }, condition: 'text 3' }, onEnter: [{ name: 'text 4', type: 'text 5', enabled: true, filter: { priorities: { with: [], without: [] }, labels: { with: [], without: [] } }, condition: { agent: 'text 6' }, maxRuns: 1.5, finalLine: 'text 7', another: 1 }], onTurnEnd: [{ name: 'text 8', type: 'text 9', enabled: true, filter: { priorities: { with: [], without: [] }, labels: { with: [], without: [] } }, condition: { agent: 'text 0' }, maxRuns: 1.5, finalLine: 'text 1', another: 1 }], onExit: [{ name: 'text 2', type: 'text 3', enabled: true, filter: { priorities: { with: [], without: [] }, labels: { with: [], without: [] } }, condition: { agent: 'text 4' }, maxRuns: 1.5, finalLine: 'text 5', another: 1 }] },
    {  },
  ] satisfies BoardColumnAutomations[],
  BoardActionConfig: [
    { id: 'text 6', name: 'text 7', type: 'webhook', config: { baseBranch: 'text 8', copyFiles: ['text 9'], agent: 'text 0', promptTemplate: 'text 1', nonInteractive: true, command: 'text 2', script: 'text 3', workingDir: 'project', url: 'text 4', method: 'PUT', body: 'text 5', headers: { b: 'text 6', a: 'text 7' } } },
    { name: 'text 8', type: 'create_worktree', config: {  } },
  ] satisfies BoardActionConfig[],
  BoardTransitionConfig: [
    { from: 'text 9', to: 'text 0', actions: ['text 1'] },
    { from: 'text 2', to: 'text 3', actions: [] },
  ] satisfies BoardTransitionConfig[],
  ShortcutConfig: [
    { id: 'text 4', label: 'text 5', icon: 'text 6', command: 'text 7' },
    { label: 'text 8', command: 'text 9' },
  ] satisfies ShortcutConfig[],
  BoardProfileEntry: [
    { agentOverride: 'text 0', modelOverride: 'text 1', effortOverride: 'text 2', permissionMode: 'auto', autoCommand: 'text 3', autoCommandMode: 'deferred', autoSpawn: true, handoffContext: true, sessionTarget: 'isolated', sessionSpawnStrategy: 'always_spawn_new', planExitTarget: 'text 4' },
    {  },
    { agentOverride: null, modelOverride: null, effortOverride: null, permissionMode: null, autoCommand: null },
  ] satisfies BoardProfileEntry[],
  BoardProfile: [
    { id: 'text 5', name: 'text 6', columns: { b: { agentOverride: 'text 7', modelOverride: 'text 8', effortOverride: 'text 9', permissionMode: 'auto', autoCommand: 'text 0', autoCommandMode: 'deferred', autoSpawn: true, handoffContext: true, sessionTarget: 'isolated', sessionSpawnStrategy: 'always_spawn_new', planExitTarget: 'text 1' }, a: { agentOverride: 'text 2', modelOverride: 'text 3', effortOverride: 'text 4', permissionMode: 'auto', autoCommand: 'text 5', autoCommandMode: 'deferred', autoSpawn: true, handoffContext: true, sessionTarget: 'isolated', sessionSpawnStrategy: 'always_spawn_new', planExitTarget: 'text 6' } }, description: 'text 7' },
    { id: 'text 8', name: 'text 9', columns: {} },
  ] satisfies BoardProfile[],
  BoardConfig: [
    { version: 1.5, columns: [{ id: 'text 0', name: 'text 1', role: 'done', description: 'text 2', icon: 'text 3', color: 'text 4', autoSpawn: true, permissionMode: 'auto', archived: true, agentOverride: 'text 5', modelOverride: 'text 6', effortOverride: 'text 7', handoffContext: true, sessionTarget: 'isolated', sessionSpawnStrategy: 'always_spawn_new', planApproval: 'manual', maxAgents: 1.5, automations: { firstMessage: { enabled: false, message: 'text 8', filter: { priorities: {  }, labels: {  } }, condition: 'text 9' }, onEnter: [{ name: 'text 0', type: 'text 1', enabled: true, filter: {  }, condition: { text: 'text 2' }, maxRuns: 1.5, finalLine: 'text 3', another: 1 }], onTurnEnd: [{ name: 'text 4', type: 'text 5', enabled: true, filter: {  }, condition: { text: 'text 6' }, maxRuns: 1.5, finalLine: 'text 7', another: 1 }], onExit: [{ name: 'text 8', type: 'text 9', enabled: true, filter: {  }, condition: { text: 'text 0' }, maxRuns: 1.5, finalLine: 'text 1', another: 1 }] }, planExitTarget: 'text 2', autoCommand: 'text 3', autoCommandMode: 'deferred' }], actions: [{ id: 'text 4', name: 'text 5', type: 'webhook', config: { baseBranch: 'text 6', copyFiles: ['text 7'], agent: 'text 8', promptTemplate: 'text 9', nonInteractive: true, command: 'text 0', script: 'text 1', workingDir: 'project', url: 'text 2', method: 'PUT', body: 'text 3', headers: { b: 'text 4', a: 'text 5' } } }], transitions: [{ from: 'text 6', to: 'text 7', actions: ['text 8'] }], shortcuts: [{ id: 'text 9', label: 'text 0', icon: 'text 1', command: 'text 2' }], prompts: [{ starter: 'suggest-prompts', name: 'text 3', icon: 'text 4', message: 'text 5', removed: true }], profiles: [{ id: 'text 6', name: 'text 7', columns: { b: { agentOverride: 'text 8', modelOverride: 'text 9', effortOverride: 'text 0', permissionMode: 'auto', autoCommand: 'text 1', autoCommandMode: 'deferred', autoSpawn: true, handoffContext: true, sessionTarget: 'isolated', sessionSpawnStrategy: 'always_spawn_new', planExitTarget: 'text 2' }, a: { agentOverride: 'text 3', modelOverride: 'text 4', effortOverride: 'text 5', permissionMode: 'auto', autoCommand: 'text 6', autoCommandMode: 'deferred', autoSpawn: true, handoffContext: true, sessionTarget: 'isolated', sessionSpawnStrategy: 'always_spawn_new', planExitTarget: 'text 7' } }, description: 'text 8' }], defaultBaseBranch: 'text 9', stopScript: 'text 0', serve: { command: 'text 1', url: 'text 2' }, _modifiedBy: 'text 3' },
    { version: 0, columns: [] },
  ] satisfies BoardConfig[],
  BoardServeConfig: [
    { command: 'text 4', url: 'text 5' },
    { command: 'text 6', url: 'text 7' },
  ] satisfies BoardServeConfig[],
};

export const values = {

};
