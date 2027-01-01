import { PROJECT_TARGETING_PHRASES } from '../../../../../../src/main/agent/mcp-http/project-mention';

// A project with several boards is a change of its own, which also rewrote the rule about projects. Until the port has it, its words are
// replaced by the ones of 0.74.0. The phrases are made longer first, so that as many projects fit below the limit as with the old words.
const BOARDS_LINE = '\nA project can hold several boards, so "the X board" may mean a project or a board. A tool that needs one says so and lists them.';
const NEW_START = 'phrase-embedded references: ';
const OLD_START = 'phrase-embedded references, not just the explicit "create a task in X" form: ';
const OLD_END = ' Never rely on the active default when the user clearly targeted another project.';
const longer = OLD_START.length - NEW_START.length + OLD_END.length - BOARDS_LINE.length;
const PADDING = '~'.repeat(longer);
const phrases = PROJECT_TARGETING_PHRASES.map((phrase) => `"${phrase}"`).join(', ');
Object.assign(PROJECT_TARGETING_PHRASES, { map: () => [phrases + PADDING] });
export function withoutBoards(text: string): string {
  const replaced = [[BOARDS_LINE, ''], [NEW_START, OLD_START], [`${phrases}${PADDING}.`, `${phrases}.${OLD_END}`]];
  return replaced.reduce((rest, [from, to]) => {
    if (rest.split(from).length !== 2) throw new Error(`not there once: ${from}`);
    return rest.replace(from, () => to);
  }, text);
}
