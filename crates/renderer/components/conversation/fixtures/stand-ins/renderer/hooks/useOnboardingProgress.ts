import { useAnswers } from '../../answers';

export const useOnboardingProgress = () => useAnswers((state) => state.progress);
export const resolveAutoSpawnLane = () => undefined;
