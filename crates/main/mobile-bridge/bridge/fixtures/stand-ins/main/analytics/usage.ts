import { note } from '../../../record/app';

export const trackFeatureUsed = (feature: string): void => note({ counts: feature });
