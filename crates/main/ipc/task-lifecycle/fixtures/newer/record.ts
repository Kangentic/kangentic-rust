// What the desktop app does with the folder of a deleted project since it changed after 0.74.0. Recorded from a clone of its repo.
import '../../../../../libraries/mcp-server/fixtures/no-builtin-modules';
import '../../../../agent/launch/fixtures/record/loading-starts';
import { given, now, own, projectScenarios, type ProjectWorld } from '../record/projects';
import '../../../../agent/launch/fixtures/record/loading-ends';
import type { Call } from '../../../../automations/fixtures/record/steps';

const failing = { 'remove-folder': { $throws: 'EBUSY: the folder is held' }, holders: 'own_tree' };
const REMOVALS: Array<[ProjectWorld, Call[]]> = [
  // A link may be left, and the rest goes.
  [{ files: own, answers: { 'delete-removed': true } }, [['remove', given()]]],
  [{ files: own, answers: { 'clear-links': { $by: { '/app/.kangentic/worktrees/one': false } } } }, [['remove', given()]]],
  [{ files: own }, [['remove', given({ worktreePathsListed: false })]]],
  [{ files: own, answers: failing }, [['remove', given()], now('was-sent', true), ['remove', given({ reapLeftRunning: true })], now('shutting-down', true), ['remove', given()]]],
  ...[999, 5000, 30_000, 120_000].map((after): [ProjectWorld, Call[]] => [
    { files: own, answers: { ...failing, 'remove-folder': { $after: after, $value: failing['remove-folder'] } } }, [['remove', given()], ['tick', after]],
  ]),
  [{ files: own, answers: { ...failing, 'remove-folder': { $after: 1000, $value: failing['remove-folder'] } } }, [
    ['delete', '/app', given()], ['tick', 10], ['delete', '/app/', given()], ['tick', 10], ['delete', '/other', given()], ['settle', '/none'], ['settle', '/app'], ['settle', '/app'], ['tick', 980], ['tick', 10], ['tick', 10], ['settle', '/app'],
  ]],
  // A link may be left, and the folder stays too.
  [{ files: own, answers: { ...failing, 'delete-removed': true } }, [['remove', given()]]],
  [{ files: own, answers: { ...failing, 'clear-links': { $by: { '/app/.kangentic/worktrees/one': false } } } }, [['remove', given()]]],
  [{ files: own, answers: failing }, [['remove', given({ worktreePathsListed: false })]]],
];

export default { 'project-folders-left': projectScenarios(REMOVALS) };
