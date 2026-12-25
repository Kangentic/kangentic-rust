import { app, later, note, orGone } from '../../../record/app';

function asked(params: Record<string, unknown>): Record<string, unknown> {
  if (typeof params.syncId !== 'string') return params;
  if (!app.syncIds.includes(params.syncId)) app.syncIds.push(params.syncId);
  const number = app.syncIds.indexOf(params.syncId) + 1;
  return { ...params, syncId: params.syncId.replace(/\d+$/, String(number)) };
}

export const retrievalClient = {
  call: async (method: string, params: Record<string, unknown>): Promise<unknown> => {
    note({ worker: method, asked: asked(params) });
    const reply = app.world.replies?.[method];
    return reply === undefined ? later() : orGone(reply);
  },
  notifyRunning: (method: string, params: Record<string, unknown>): void => { note({ workerHears: method, asked: asked(params) }); },
};
