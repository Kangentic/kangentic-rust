/** The walks of this crate. `scripts/port-walk.ts` says how to play them. */
import { CONVERSATION_WALKS } from './conversation-walks';

/** The time in both pages. */
const NOW = Date.parse('2026-11-02T09:05:00.000Z');
Date.now = () => NOW;

/** A page that is not in front may not write to the clipboard. Both stages tell of what was written. */
const written: string[] = [];
Object.assign(window, { written });
navigator.clipboard.writeText = (text) => {
  written.push(text);
  return Promise.resolve();
};

export const walks = [...CONVERSATION_WALKS];
