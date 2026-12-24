// Records the original's workflow code.
import format from './record/format';
import rules from './record/rules';
import small from './record/small';

export default { ...rules, ...format, ...small };
