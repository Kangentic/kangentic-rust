import '../../tool-server/fixtures/record/no-builtin-modules';
import './http-listener';
import { takeAwayDisk } from '../../tool-server/fixtures/record/empty-disk';
import { recordings as agentListRecordings } from './recordings/agent-list';
import { recordings as connectionRecordings } from './recordings/connection-check';
import { recordings as hookRecordings } from './recordings/hooks';
import { recordings as projectContextRecordings } from './recordings/project-context';
import { recordings as registryRecordings } from './recordings/registry';
import { recordings as serverRecordings } from './recordings/server';
import { recordings as transcriptRecordings } from './recordings/transcripts';

takeAwayDisk();

export default {
  ...agentListRecordings,
  ...connectionRecordings,
  ...hookRecordings,
  ...projectContextRecordings,
  ...registryRecordings,
  ...transcriptRecordings,
  // Last, because its made-up app changes the originals for good.
  ...serverRecordings,
};
