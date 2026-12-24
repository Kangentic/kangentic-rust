// In place of the rules for the keyboard of a terminal that arrives, which another crate has. A walk says the answer.
import { play } from '../hooks/useTerminal';

export type ArrivalFocusSite = string;

export function mayTakeArrivalFocus(sessionId: string | null, site: ArrivalFocusSite, element: HTMLElement | null = null): boolean {
  play()?.hear('may focus', sessionId, site, Boolean(element));
  return play()?.mayFocus ?? true;
}
export const claimArrivalFocus = (): void => {};
export const isArrivalClaimed = (): boolean => false;
export const isArrivingTerminalVisible = (): boolean => true;
export const windowFocusFingerprint = (): string => '';
export const focusIsInTypingSurface = (): boolean => Boolean(document.activeElement?.matches('input, textarea, select, [contenteditable="true"]'));
