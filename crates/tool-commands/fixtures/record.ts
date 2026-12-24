import './record/no-builtin-modules';
import { agents } from './record/agents';
import { artifacts } from './record/artifacts';
import { backlog } from './record/backlog';
import { board } from './record/board';
import { columns } from './record/columns';
import { designGuide } from './record/design-guide';
import { inventory } from './record/inventory';
import { rules } from './record/rules';
import { search_ } from './record/search';
import { sessions } from './record/sessions';
import { tasks } from './record/tasks';
import { workflows } from './record/workflows';

export default { ...rules, ...inventory, ...search_, ...board, ...agents, ...columns, ...tasks, ...backlog, ...sessions, ...workflows, ...artifacts, ...designGuide };
