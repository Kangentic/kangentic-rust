import type { AgentCapabilities, SessionEvent, SessionHistoryParseResult, SessionUsagePatch, TranscriptEntry } from '../../../../../../../src/shared/types';

/** The value without the members that are `undefined`, which JSON does not have. */
export const withoutUndefined = <Value extends object>(value: Value): Partial<Value> => Object.fromEntries(Object.entries(value).filter(([, member]) => member !== undefined)) as Partial<Value>;

// The app only hands the values below on. It never writes them down or compares their text, so the port has their members
// in the one order of their type, where the original's depends on the code that made them.

const ordered = <Value extends object>(value: Value, first: string[]): Value => {
  const members = value as Record<string, unknown>;
  const rest = Object.keys(members).filter((name) => !first.includes(name));
  return Object.fromEntries([...first.filter((name) => name in members), ...rest].map((name) => [name, members[name]])) as Value;
};

/** The notice that the start of a conversation was left out. */
export const inEntryOrder = (entry: TranscriptEntry): TranscriptEntry => (entry.kind === 'system' ? ordered(entry, ['kind', 'uuid', 'ts', 'subtype', 'text', 'origin', 'earlierHistory']) : entry);

const EVENT = ['ts', 'type', 'tool', 'detail', 'toolId', 'subagentId', 'planMode', 'noActivityHold', 'expiresAfterMs', 'urls', 'urlsTitle', 'urlsMissing', 'launchesSubagent', 'waitKind', 'costUsd', 'inputTokens', 'outputTokens'];
/** What a session did. */
export const inEventOrder = (event: SessionEvent): SessionEvent => ordered(event, EVENT);

/** What a session used. */
export const inUsageOrder = (patch: SessionUsagePatch): SessionUsagePatch => {
  const usage = ordered(patch, ['cost', 'toolCallCount', 'model', 'contextWindow']);
  if (usage.contextWindow) usage.contextWindow = ordered(usage.contextWindow, ['usedPercentage', 'usedTokens', 'cacheTokens', 'totalInputTokens', 'totalOutputTokens', 'contextWindowSize']);
  return usage;
};

/** What a session did and used, in a part of its history. */
export const inReadingOrder = (result: SessionHistoryParseResult): SessionHistoryParseResult => ({ ...result, usage: result.usage && inUsageOrder(result.usage), events: result.events.map(inEventOrder) });

/** The port has `null` for the input of a call that names none, where the original has no input. */
export const withToolInput = (entry: TranscriptEntry): TranscriptEntry => (entry.kind === 'assistant' ? { ...entry, blocks: entry.blocks.map((block) => (block.type === 'tool_use' ? { ...block, input: block.input ?? null } : block)) } : entry);

/** What a CLI can be told. */
export const inCapabilityOrder = (capabilities: AgentCapabilities): AgentCapabilities => ordered(capabilities, ['supportsModelOverride', 'models', 'modelDisplayNames', 'effortLevels']);
