// A report goes to the story and not to the error service, which this recorder refuses.
import { outside } from '../../../recordings/outside';

export type ErrorReportContexts = Record<string, Record<string, unknown>>;
export type HandledReportLevel = 'error' | 'warning';

export function reportHandledError(error: Error, tags: Record<string, string> = {}, contexts: ErrorReportContexts = {}, fingerprint?: string[], level: HandledReportLevel = 'error'): boolean {
  // Only a stack that the story made up is the same on every computer.
  const stack = error.stack?.includes('at recorded') ? error.stack : null;
  outside.report(error.name, error.message, stack, { ...tags }, contexts, fingerprint ?? null, level);
  return true;
}

export const reportHandledMessage = (): boolean => false;
export const reportDescriptorTableHigh = (): void => undefined;
export const isErrorReportingActive = (): boolean => false;
export const addRelayDialBreadcrumb = (): void => undefined;
export const setSqliteBusyContextSource = (): void => undefined;
export const setErrorReportingUser = (): void => undefined;
export const setHostMemoryContext = (): void => undefined;
export const setHostMemoryCensusContext = (): void => undefined;
export const reportHostMemoryCensus = (): boolean => false;
