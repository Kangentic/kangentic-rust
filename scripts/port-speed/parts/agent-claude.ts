// The original's half of the part `agent-claude`: reading a conversation of 5 MB that Claude wrote.
import fs from 'node:fs';
import path from 'node:path';
import {
  parseClaudeTranscript, parseClaudeTranscriptUsage, parseClaudeTranscriptWindow, readClaudeTranscriptPage, resetIncrementalParseStateForTests,
} from '../../../src/main/agent/adapters/claude/transcript-parser';
import { ClaudeStatusParser } from '../../../src/main/agent/adapters/claude/status-parser';
import type { TranscriptEntry } from '../../../src/shared/types';
import { caseFrom, inputFolder, read, speedCase } from '../kit';

const said = (entries: TranscriptEntry[]): string => `${entries.length} entries, ${JSON.stringify(entries).length} characters`;

const transcript = path.join(inputFolder, 'speed.jsonl');
const more = read('more.jsonl');
/** What the board's message trail reads at a time (`MESSAGE_TRAIL_WINDOW_BYTES`). */
const LAST_WINDOW = 256 * 1024;
const PAGE = 1024 * 1024;

/**
 * Conversations that were read once and grew by 10 lines. A group makes several before it reads the first one, so each
 * has a file of its own. They are let go when the next group starts, outside the time.
 */
const size = fs.statSync(transcript).size;
let grown: TranscriptEntry[][] = [];
let made = 0;
let isRead = false;
async function grownTranscript(holds: boolean): Promise<string> {
  if (isRead) { resetIncrementalParseStateForTests(); grown = []; made = 0; isRead = false; }
  const file = path.join(process.env.PORT_SPEED_HOME ?? '', `grown-${made}.jsonl`);
  made += 1;
  if (fs.existsSync(file)) fs.truncateSync(file, size); else fs.copyFileSync(transcript, file);
  const entries = await parseClaudeTranscript(file);
  if (holds) grown.push(entries);
  fs.appendFileSync(file, more);
  // What the first read left behind is not part of the second.
  globalThis.gc?.();
  return file;
}
const readOn = (file: string): Promise<TranscriptEntry[]> => { isRead = true; return parseClaudeTranscript(file); };

export default (async (): Promise<void> => {
  await speedCase('read a conversation of 5 MB', () => { resetIncrementalParseStateForTests(); return parseClaudeTranscript(transcript); }, said);
  resetIncrementalParseStateForTests();
  await speedCase('read its last 256 KB', () => parseClaudeTranscriptWindow(transcript, size - LAST_WINDOW, LAST_WINDOW), ({ entries }) => said(entries));
  await speedCase('read a page of 1 MB in the middle', () => readClaudeTranscriptPage(transcript, { direction: 'around', position: size / 2, maxBytes: PAGE }), (result) => (result.status === 'ok' ? said(result.page.entries) : result.status));
  await speedCase('sum its usage', () => parseClaudeTranscriptUsage(transcript), (usage) => `${usage?.inputTokens} ${usage?.outputTokens}`);
  await caseFrom('read 10 new lines, the last result held', () => grownTranscript(true), readOn, said);
  await caseFrom('read 10 new lines, the last result let go', () => grownTranscript(false), readOn, said);

  const statuses = JSON.parse(read('statuses.json')) as string[];
  await speedCase('read 1,000 status updates', () => {
    let length = 0;
    for (let index = 0; index < 1000; index += 1) length += ClaudeStatusParser.parseStatus(statuses[index % 2])?.transcriptPath?.length ?? 0;
    return length;
  }, String);
})();
