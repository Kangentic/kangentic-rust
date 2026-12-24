// The allocator over the leases and the busy ports of the recorded world. The original's probe opens sockets, which a
// recording may not do. `kangentic-pty-host` has the allocator itself, and its tests.
import type { Lease } from '../../../record/world';

const world = () => globalThis.recordedWorld;
const leases = (): Lease[] => {
  const ports = (world().ports ??= {});
  return (ports.leases ??= []);
};
const held = (taskId: string) => leases().filter((lease) => lease.taskId === taskId).map((lease) => lease.port).sort((left, right) => left - right);
const ownerOf = (port: number) => leases().find((lease) => lease.port === port)?.taskId;

export const DEFAULT_DEV_PORT_RANGE_START = 7300;
export const DEFAULT_DEV_PORT_RANGE_END = 7499;
export const isPortFree = async (port: number) => !(world().ports?.busy ?? []).includes(port);
export const getDevPortForTask = (taskId: string) => held(taskId)[0] ?? null;
export const getDevPortsForTask = held;
export const releaseDevPortForTask = () => { throw new TypeError('No command calls this.'); };

export async function reserveDevPorts(projectId: string, taskId: string, count: number, options?: { rangeStart?: number; rangeEnd?: number; takenOnHost?: ReadonlySet<number> }) {
  const reserved = held(taskId);
  if (reserved.length >= count) return reserved.slice(0, count);
  const end = options?.rangeEnd ?? DEFAULT_DEV_PORT_RANGE_END;
  for (let port = options?.rangeStart ?? DEFAULT_DEV_PORT_RANGE_START; port <= end && reserved.length < count; port += 1) {
    if (ownerOf(port) || options?.takenOnHost?.has(port) || !(await isPortFree(port))) continue;
    leases().push({ port, projectId, taskId });
    reserved.push(port);
  }
  return reserved;
}

export async function describeDevPorts(taskId: string, ports: number[]) {
  const statuses = [];
  for (const port of ports) {
    const owner = ownerOf(port);
    statuses.push({ port, reservation: owner ? (owner === taskId ? 'this-task' : 'other-task') : null, listening: !(await isPortFree(port)) });
  }
  return statuses;
}
