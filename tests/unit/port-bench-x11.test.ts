import { describe, expect, it } from 'vitest';
import { windowsIn } from '../../scripts/port-bench/x11.mjs';

// As `xwininfo -root -tree` writes it.
const TREE = `
xwininfo: Window id: 0x50e (the root window) (has no name)

  Root window id: 0x50e (the root window) (has no name)
  Parent window id: 0x0 (none)
     3 children:
     0x600007 "Kangentic Port": ("kangentic-app" "Kangentic-app")  1280x800+60+20  +60+20
        2 children:
        0x800001 (has no name): ()  640x400+640+-20  +700+0
           1 child:
           0x900003 "a page 10x10 ": ()  640x400+0+0  +700+0
     0x400001 (has no name): ()  10x10+-100+-100  +-100+-100
`;

describe('what an X11 screen says of its windows', () => {
  it('is each window with its size and how deep it is, and never the screen itself', () => {
    expect(windowsIn(TREE)).toEqual([
      { id: '0x600007', width: 1280, height: 800, depth: 5 },
      { id: '0x800001', width: 640, height: 400, depth: 8 },
      { id: '0x900003', width: 640, height: 400, depth: 11 },
      { id: '0x400001', width: 10, height: 10, depth: 5 },
    ]);
  });
});
