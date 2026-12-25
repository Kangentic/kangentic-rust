import { note } from '../../../record/app';

export const trackEvent = (event: string, props: unknown): void => note({ counts: event, props });
