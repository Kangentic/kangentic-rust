// What the desktop app's server tells each caller as it connects, in newer words than 0.74.0. Recorded from a clone of its repo, with
// `--original <folder>`.
import '../../../mcp-http/fixtures/record/no-builtin-modules';
import '../http-listener';
import { takeAwayDisk } from '../../../mcp-http/fixtures/record/empty-disk';
import { withoutBoards } from '../../../mcp-http/fixtures/newer/without-boards';
import { HELLO, SCENES, served, type Scene } from '../recordings/server';

takeAwayDisk();

const greetings = SCENES.map((scene): Scene => ({ ...scene, posts: scene.posts.filter(([, message]) => message === HELLO) }));

export default {
  'server-instructions-of-callers': {
    call: (scene: Scene) => // An answer run is told nothing about projects.
    served(scene, (text) => (text.includes('PROJECT ROUTING RULE') ? withoutBoards(text) : text)),
    now: '2026-08-04T12:00:00.000Z',
    inputs: greetings.filter((scene) => scene.posts.length > 0).map((scene): [Scene] => [scene]),
  },
};
