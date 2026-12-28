// Which messages each file of handlers registers, and the classes of the errors a window tells apart.
import { AgentCliNotFoundError } from '../../../../../../src/main/agent/shared/agent-cli-not-found';
import { LocalArtifactRefusal } from '../../../../../../src/main/artifacts/local/local-artifact-store';
import { BoardConfigUnreadableError } from '../../../../../../src/main/config/board-config/config-helpers';
import { registerAccountHandlers } from '../../../../../../src/main/ipc/handlers/accounts';
import { registerBacklogHandlers } from '../../../../../../src/main/ipc/handlers/backlog';
import { registerBoardHandlers } from '../../../../../../src/main/ipc/handlers/board';
import { registerBrowserHandlers } from '../../../../../../src/main/ipc/handlers/browser';
import { registerCommandTerminalRestoreHandlers } from '../../../../../../src/main/ipc/handlers/command-terminal-restore';
import { registerGitActionHandlers } from '../../../../../../src/main/ipc/handlers/git-actions';
import { registerGitDiffHandlers } from '../../../../../../src/main/ipc/handlers/git-diff';
import { registerLeftoverProcessHandlers } from '../../../../../../src/main/ipc/handlers/leftover-processes';
import { registerLocalArtifactHandlers } from '../../../../../../src/main/ipc/handlers/local-artifacts';
import { registerMcpServerHandlers } from '../../../../../../src/main/ipc/handlers/mcp-server';
import { registerMobileBridgeHandlers } from '../../../../../../src/main/ipc/handlers/mobile-bridge';
import { registerMonitorHandlers } from '../../../../../../src/main/ipc/handlers/monitor';
import { registerPopOutHandlers } from '../../../../../../src/main/ipc/handlers/pop-out';
import { registerProjectPausedTasksHandlers } from '../../../../../../src/main/ipc/handlers/project-paused-tasks';
import { registerProjectHandlers } from '../../../../../../src/main/ipc/handlers/projects';
import { registerSearchHandlers } from '../../../../../../src/main/ipc/handlers/search';
import { registerSystemHandlers } from '../../../../../../src/main/ipc/handlers/system';
import { registerTaskDetailOwnershipHandlers } from '../../../../../../src/main/ipc/handlers/task-detail-ownership';
import { registerTaskMoveHandlers } from '../../../../../../src/main/ipc/handlers/task-move';
import { registerTaskArchiveHandlers } from '../../../../../../src/main/ipc/handlers/task-archive';
import { registerTaskBranchHandlers } from '../../../../../../src/main/ipc/handlers/task-branch';
import { registerTaskCrudHandlers } from '../../../../../../src/main/ipc/handlers/task-crud';
import { registerTaskRuntimeOverrideHandlers } from '../../../../../../src/main/ipc/handlers/task-runtime-override';
import { CommandTerminalStartError, registerTransientSessionHandlers } from '../../../../../../src/main/ipc/handlers/transient-sessions';
import { registerTranscriptHandlers } from '../../../../../../src/main/ipc/handlers/transcripts';
import { registerUsageStatsHandlers } from '../../../../../../src/main/ipc/handlers/usage-stats';
import { registerWorkflowHandlers } from '../../../../../../src/main/ipc/handlers/workflows';
import { RemoteHostRemovedError } from '../../../../../../src/main/remote/remote-launch';
import { WorkflowRequestError } from '../../../../../../src/main/workflows/workflow-requests';
import { RefusalError, SignInRefusedError } from '../../../../../../src/shared/error-reporting/refusal';
import { isUserConfigurationError, UserConfigurationError } from '../../../../../../src/shared/error-reporting/user-configuration-error';
import { provideElectron } from './electron';

type Register = (context: never) => unknown;

const FILES: Record<string, Register[]> = {
  accounts: [registerAccountHandlers],
  projects: [registerProjectHandlers],
  'task-move': [registerTaskMoveHandlers],
  'task-settings': [registerTaskRuntimeOverrideHandlers],
  'leftover-processes': [registerLeftoverProcessHandlers],
  'local-artifacts': [registerLocalArtifactHandlers],
  'command-terminals': [registerTransientSessionHandlers, registerCommandTerminalRestoreHandlers],
  board: [registerBoardHandlers],
  backlog: [registerBacklogHandlers],
  'git-diff': [registerGitDiffHandlers],
  'git-actions': [registerGitActionHandlers],
  browser: [registerBrowserHandlers],
  search: [registerSearchHandlers],
  'phone-settings': [registerMobileBridgeHandlers],
  monitor: [registerMonitorHandlers],
  'paused-tasks': [registerProjectPausedTasksHandlers],
  'mcp-server': [registerMcpServerHandlers],
  'task-details': [registerTaskDetailOwnershipHandlers],
  'pop-outs': [registerPopOutHandlers],
  'task-crud': [registerTaskCrudHandlers],
  'task-archive': [registerTaskArchiveHandlers],
  'task-branch': [registerTaskBranchHandlers],
  workflows: [registerWorkflowHandlers],
  transcripts: [registerTranscriptHandlers],
  'usage-stats': [registerUsageStatsHandlers],
  system: [registerSystemHandlers],
};

/** Stands for any part of the app: every member of it, and every answer, is itself again. */
const anything: unknown = new Proxy(function part() { /* only its members count */ }, {
  get: (_, name) => {
    if (name === 'then') return undefined;
    if (name === Symbol.toPrimitive) return () => '';
    if (name === Symbol.iterator) return () => [][Symbol.iterator]();
    return anything;
  },
  set: () => true,
  apply: () => anything,
  construct: () => anything as object,
});

function registered(file: string): string[] {
  const names: string[] = [];
  const register = (name: string) => { names.push(name); };
  provideElectron({ ipcMain: { handle: register, on: register } });
  for (const handlers of FILES[file]) handlers(anything as never);
  return names.sort();
}

const ERRORS: Record<string, (message: string) => Error> = {
  refusal: (message) => new RefusalError(message),
  'sign-in': (message) => new SignInRefusedError(message),
  artifact: (message) => new LocalArtifactRefusal(message),
  'user-configuration': (message) => new UserConfigurationError(message),
  'board-file': (message) => new BoardConfigUnreadableError('kangentic.json', message),
  'no-program': (message) => new AgentCliNotFoundError('claude', message),
  'removed-host': (message) => new RemoteHostRemovedError(message),
  workflow: (message) => new WorkflowRequestError(message),
  'terminal-start': (message) => new CommandTerminalStartError('spawn-failed', message),
  plain: (message) => new Error(message),
};

export default {
  'registered-messages': { call: registered, inputs: Object.keys(FILES).map((file): [string] => [file]) },
  'failure-classes': {
    call: (kind: string) => { const error = ERRORS[kind]('Why'); return [error.name, isUserConfigurationError(error), (error as { code?: string }).code ?? null]; },
    inputs: Object.keys(ERRORS).map((kind): [string] => [kind]),
  },
};
