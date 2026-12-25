// The original's half of the part `agents-codex-aider`: reading a rollout of 5 MB that Codex wrote.
import fs from 'node:fs';
import path from 'node:path';
import { parseCodexTranscript, readCodexTranscriptPage } from '../../../src/main/agent/adapters/codex/transcript-parser';
import { codexTranscriptUsage } from '../../../src/main/agent/adapters/codex/transcript-usage';
import type { TranscriptEntry } from '../../../src/shared/types';
import { inputFolder, read, speedCase } from '../kit';

const said = (entries: TranscriptEntry[]): string => `${entries.length} entries, ${JSON.stringify(entries).length} characters`;

const SESSION = 'speed';
const PAGE = 1024 * 1024;
const rollout = path.join(inputFolder, 'speed.jsonl');
const size = fs.statSync(rollout).size;
/** The rollout 10 lines later. Codex's reader keeps nothing between two reads, so it reads all of it again. */
const grown = path.join(process.env.PORT_SPEED_HOME ?? '', 'grown.jsonl');
fs.writeFileSync(grown, read('speed.jsonl') + read('more.jsonl'));

export default (async (): Promise<void> => {
  await speedCase('read a rollout of 5 MB', () => parseCodexTranscript(SESSION, rollout), said);
  await speedCase('read a page of 1 MB in the middle', () => readCodexTranscriptPage(SESSION, rollout, { direction: 'around', position: Math.floor(size / 2), maxBytes: PAGE }), (result) => (result.status === 'ok' ? said(result.page.entries) : result.status));
  await speedCase('sum its usage', () => codexTranscriptUsage(rollout), (usage) => `${usage?.inputTokens} ${usage?.outputTokens}`);
  await speedCase('read it again with 10 new lines', () => parseCodexTranscript(SESSION, grown), said);
})();
