import * as accounts from './accounts';
import * as activity from './activity';
import * as agent_runtime from './agent_runtime';
import * as agents from './agents';
import * as artifacts from './artifacts';
import * as automations from './automations';
import * as backlog from './backlog';
import * as board_config from './board_config';
import * as board_prompts from './board_prompts';
import * as bridge from './bridge';
import * as browser from './browser';
import * as command_terminal from './command_terminal';
import * as config from './config';
import * as connections from './connections';
import * as dev from './dev';
import * as diagnostics from './diagnostics';
import * as dialogs from './dialogs';
import * as dictation from './dictation';
import * as git from './git';
import * as imports from './imports';
import * as knowledge_graph from './knowledge_graph';
import * as mobile from './mobile';
import * as monitor from './monitor';
import * as permissions from './permissions';
import * as pop_out from './pop_out';
import * as processes from './processes';
import * as projects from './projects';
import * as pull_requests from './pull_requests';
import * as releases from './releases';
import * as search from './search';
import * as sessions from './sessions';
import * as ssh from './ssh';
import * as swimlanes from './swimlanes';
import * as task_report from './task_report';
import * as tasks from './tasks';
import * as theme from './theme';
import * as transcripts from './transcripts';
import * as usage from './usage';
import * as workflows from './workflows';

/** Every sample and every union's values, by the crate module that holds the type. */
export const modules: Record<string, { samples: Record<string, unknown[]>; values: Record<string, string[]> }> = {
  accounts,
  activity,
  'agent-runtime': agent_runtime,
  agents,
  artifacts,
  automations,
  backlog,
  'board-config': board_config,
  'board-prompts': board_prompts,
  bridge,
  browser,
  'command-terminal': command_terminal,
  config,
  connections,
  dev,
  diagnostics,
  dialogs,
  dictation,
  git,
  imports,
  'knowledge-graph': knowledge_graph,
  mobile,
  monitor,
  permissions,
  'pop-out': pop_out,
  processes,
  projects,
  'pull-requests': pull_requests,
  releases,
  search,
  sessions,
  ssh,
  swimlanes,
  'task-report': task_report,
  tasks,
  theme,
  transcripts,
  usage,
  workflows,
};
