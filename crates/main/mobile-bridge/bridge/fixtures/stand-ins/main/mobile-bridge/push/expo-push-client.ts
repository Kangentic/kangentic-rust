import { wake } from '../../../../record/relay';

export const createExpoWakeChannel = () => ({ send: wake });
