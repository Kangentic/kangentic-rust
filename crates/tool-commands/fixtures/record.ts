import './record/no-builtin-modules';
import { agents } from './record/agents';
import { board } from './record/board';
import { columns } from './record/columns';
import { inventory } from './record/inventory';
import { rules } from './record/rules';
import { search_ } from './record/search';

export default { ...rules, ...inventory, ...search_, ...board, ...agents, ...columns };
