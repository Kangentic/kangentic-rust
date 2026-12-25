// The original's half of the part `shared-domain`: work on long texts that both processes of the app share.
import { deepMergeConfig } from '../../../src/shared/config/object-utils';
import { diffStats } from '../../../src/shared/conversation/tool-diff';
import { renderTranscriptBudgeted, searchTranscript, transcriptToMarkdown, TRANSCRIPT_CHAR_BUDGET } from '../../../src/shared/conversation/transcript-format';
import { createHyperlinkStripper, stripAnsiEscapes } from '../../../src/shared/terminal/ansi-strip';
import type { TranscriptEntry } from '../../../src/shared/types';
import { read, speedCase } from '../kit';

const entries = JSON.parse(read('entries.json')) as TranscriptEntry[];
const output = JSON.parse(read('output.json')) as { agent: string[]; log: string[] };
const [agent, log] = [output.agent.join(''), output.log.join('')];
const settings = JSON.parse(read('settings.json')) as { base: Record<string, unknown>; overrides: Record<string, unknown> };
const versions = JSON.parse(read('versions.json')) as { old: string; new: string };
const length = (text: string): string => String(text.length);

function withoutLinks(chunks: string[]): number {
  const strip = createHyperlinkStripper();
  return chunks.reduce((units, chunk) => units + strip(chunk).length, 0);
}

export default (async (): Promise<void> => {
  await speedCase('write a conversation of 1 MB as Markdown', () => transcriptToMarkdown(entries), length);
  await speedCase('write its last 50,000 characters', () => renderTranscriptBudgeted(entries, { charBudget: TRANSCRIPT_CHAR_BUDGET }), (rendered) => `${rendered.renderedEntries} ${rendered.markdown.length}`);
  await speedCase('search it for a word it has', () => searchTranscript(entries, 'Terminal output'), (found) => String(found.length));
  await speedCase('search it for a word it has not', () => searchTranscript(entries, 'Zebra crossing'), (found) => String(found.length));
  await speedCase('strip 1 MB of a build log', () => stripAnsiEscapes(log), length);
  await speedCase('strip 1 MB of an agent', () => stripAnsiEscapes(agent), length);
  await speedCase('take the links out of 1 MB of an agent, chunk by chunk', () => withoutLinks(output.agent), String);
  await speedCase("put a project's settings over the app's, 100 times", () => {
    let merged = {};
    for (let index = 0; index < 100; index += 1) merged = deepMergeConfig(settings.base, settings.overrides);
    return merged;
  }, (merged) => length(JSON.stringify(merged)));
  await speedCase('count the changed lines of a file of 400', () => diffStats([{ oldText: versions.old, newText: versions.new }]), ({ added, removed }) => `${added} ${removed}`);
})();
