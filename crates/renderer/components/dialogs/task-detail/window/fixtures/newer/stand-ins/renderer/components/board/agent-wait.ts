export { agentActivityMark } from '../../../../../stand-ins/parts';
/** `ui-board` has recordings of the real one. Without a reason it knows only that there is a question. */
export const agentWaitKind = (activity: string | undefined) => (activity === 'permission' ? 'unknown' : null);
