/**
 * What an X11 screen says of its windows, for the scripts that drive the port's window on Linux. The programs `xwininfo`
 * and `xdotool` ask it.
 */
import { execFileSync } from 'node:child_process';

const ask = (program, ...args) => execFileSync(program, args, { encoding: 'utf8', maxBuffer: 16 * 1024 * 1024 });

/** Every window of a tree that `xwininfo -tree` wrote: its number, its size and how deep it is. */
export function windowsIn(tree) {
  return [...tree.matchAll(/^( +)(0x[0-9a-f]+) .*?\s(\d+)x(\d+)\+-?\d+\+-?\d+\s/gm)].map(([, space, id, width, height]) => ({
    id, width: Number(width), height: Number(height), depth: space.length,
  }));
}

/**
 * How many windows of this size a person can see. A pane has no name on X11, so its size tells it. One inside another of
 * the same size, as Chromium's own in the pane, counts once.
 */
export function shownOfSize({ width, height }) {
  const near = (one) => Math.abs(one.width - width) <= 1 && Math.abs(one.height - height) <= 1;
  const found = windowsIn(ask('xwininfo', '-root', '-tree')).filter(near);
  const top = Math.min(...found.map(({ depth }) => depth));
  return found.filter(({ depth, id }) => depth === top && ask('xwininfo', '-id', id).includes('Map State: IsViewable')).length;
}
