import { recordings as agentListRecordings } from './recordings/agent-list';
import { recordings as hookRecordings } from './recordings/hooks';
import { recordings as registryRecordings } from './recordings/registry';
import { recordings as transcriptRecordings } from './recordings/transcripts';

export default {
  ...agentListRecordings,
  ...hookRecordings,
  ...registryRecordings,
  ...transcriptRecordings,
};
