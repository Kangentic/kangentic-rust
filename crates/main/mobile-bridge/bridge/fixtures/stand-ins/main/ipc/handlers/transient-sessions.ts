import { AgentCliNotFoundError } from '../../../../../../../../../src/main/agent/shared/agent-cli-not-found';
import { later, note } from '../../../../record/app';

export class CommandTerminalStartError extends Error {
  readonly code: string;

  constructor(code: string, message: string) {
    super(message);
    this.name = 'CommandTerminalStartError';
    this.code = code;
  }
}

/** A later step of the script says how the start ends. */
export async function startCommandTerminal(_context: unknown, input: object): Promise<unknown> {
  note({ startsTerminal: input });
  const outcome = (await later()) as { refused?: [string, string]; missing?: string };
  if (outcome.refused) throw new CommandTerminalStartError(...outcome.refused);
  if (outcome.missing) throw new AgentCliNotFoundError('claude', outcome.missing);
  return outcome;
}
