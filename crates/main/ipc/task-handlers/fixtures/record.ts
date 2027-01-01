// Records what the original's handlers of the messages about tasks, projects and files do.
import '../../../../libraries/mcp-server/fixtures/no-builtin-modules';
import '../../../agent/launch/fixtures/record/loading-starts';
import artifacts from './record/artifacts';
import git from './record/git';
import leftovers from './record/leftovers';
import moveEndsAgent from './record/move-ends-agent';
import projects from './record/projects';
import relocations from './record/relocations';
import resumes from './record/resumes';
import search from './record/search';
import sessions from './record/sessions';
import moves from './record/task-move';
import windows from './record/windows';
import '../../../agent/launch/fixtures/record/loading-ends';

export default { ...artifacts, ...git, ...leftovers, ...moveEndsAgent, ...moves, ...projects, ...relocations, ...resumes, ...search, ...sessions, ...windows };
