import { app } from '../../../../record/app';

export const readQueueSnapshot = () => app.world.queue ?? { columns: [], global: [] };
