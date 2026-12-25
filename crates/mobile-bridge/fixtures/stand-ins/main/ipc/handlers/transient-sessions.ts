export class CommandTerminalStartError extends Error {}

export async function startCommandTerminal(): Promise<never> {
  throw new Error('no script starts a Command Terminal');
}
