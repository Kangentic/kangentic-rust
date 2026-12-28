import { note, world } from './noted';

export const isStallProfilerRunning = (): boolean => world.devtoolsRunning.has('profiler');
export const stallProfileDirectory = (userData: string): string => `${userData}/stall-profiles`;
export const startStallProfiler = (directory: string): void => {
  note('start-profiler', directory);
  world.devtoolsRunning.add('profiler');
};
export const stopStallProfiler = (): void => {
  note('stop-profiler');
  world.devtoolsRunning.delete('profiler');
};
