import { note } from './noted';

export const createComposedWidthSampler = () => ({ listener: 'sampler', dispose: () => note('dispose-sampler') });
