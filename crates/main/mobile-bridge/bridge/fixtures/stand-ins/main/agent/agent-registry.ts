import { app } from '../../../record/app';

/** `far` runs on servers, `near` never does. */
export const agentRegistry = {
  list: () => ['near', 'far'],
  get: (name: string) => {
    if (name === 'far') return { sessionType: 'far_agent', remoteExecution: { knownTargets: () => app.world.remoteTargets ?? [] } };
    return name === 'near' ? { sessionType: 'near_agent' } : {};
  },
};
