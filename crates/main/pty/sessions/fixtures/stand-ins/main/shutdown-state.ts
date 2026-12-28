// The original's flag cannot be taken back, and each story needs one of its own.
import { outside } from '../../recordings/outside';

export function isShuttingDown(): boolean {
  return outside.isShuttingDown;
}

export function setShuttingDown(): void {
  outside.isShuttingDown = true;
}
