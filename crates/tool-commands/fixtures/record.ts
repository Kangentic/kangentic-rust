import './record/no-builtin-modules';
import { inventory } from './record/inventory';
import { rules } from './record/rules';

export default { ...rules, ...inventory };
