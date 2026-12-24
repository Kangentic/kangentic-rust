// Records what the original's handlers of the messages about tasks, projects and files do.
import '../../mcp-server/fixtures/no-builtin-modules';
import '../../agent-launch/fixtures/record/loading-starts';
import git from './record/git';
import relocations from './record/relocations';
import sessions from './record/sessions';
import windows from './record/windows';
import '../../agent-launch/fixtures/record/loading-ends';

export default { ...git, ...relocations, ...sessions, ...windows };
