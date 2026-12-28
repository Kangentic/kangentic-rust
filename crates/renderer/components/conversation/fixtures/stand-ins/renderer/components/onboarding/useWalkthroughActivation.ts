import { useConfigStore } from '../../../../../../../../../src/renderer/stores/config-store';
import type { OnboardingStepKey } from '../../../../../../../../../src/shared/types';

const startStep = ({ key }: { key: OnboardingStepKey }) => useConfigStore.getState().setWalkthroughStep(key);
export const useWalkthroughActivation = () => ({ startStep, closeStepSurfaces: () => {} });
