import { note } from '../../devtools/main/noted';

export const addTerminalTraceListener = (listener: unknown): void => note('listen', listener);
export const recordTerminalTrace = (): void => note('record');
