import { app } from '../../../record/app';

/** `far` runs on servers, `near` never does. */
export const agentRegistry = {
  list: () => ['near', 'far'],
  get: (name: string) => (name === 'far' ? { remoteExecution: { knownTargets: () => app.world.remoteTargets ?? [] } } : {}),
};
