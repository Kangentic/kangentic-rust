import { PROJECT_TARGETING_PHRASES } from '../../../../../../src/main/agent/mcp-http/project-mention';

// No tool of the port asks for a board yet, because its tools that write reach the first board alone. So the sentence that says one does is
// left out. The phrases are made shorter by its length first, so that as many projects fit below the limit as without it.
const SENTENCE = ' A tool that needs one says so and lists them.';
const phrases = PROJECT_TARGETING_PHRASES.map((phrase) => `"${phrase}"`).join(', ');
const shorter = phrases.slice(0, -SENTENCE.length);
Object.assign(PROJECT_TARGETING_PHRASES, { map: () => [shorter] });
export function withoutBoards(text: string): string {
  return [[SENTENCE, ''], [`references: ${shorter}.`, `references: ${phrases}.`]].reduce((rest, [from, to]) => {
    if (rest.split(from).length !== 2) throw new Error(`not there once: ${from}`);
    return rest.replace(from, () => to);
  }, text);
}
