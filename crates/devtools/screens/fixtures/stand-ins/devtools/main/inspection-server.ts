import { note, world } from './noted';

export async function startInspectionServer(): Promise<number | null> {
  note('start-server');
  return world.devtoolsPort;
}
export const stopInspectionServer = (): void => note('stop-server');
