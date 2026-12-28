// Records the original's workflow code.
import '../../../libraries/mcp-server/fixtures/no-builtin-modules';
import format from './record/format';
import rules from './record/rules';
import small from './record/small';
// Last, so that the others keep the numbers of their tasks.
import agent from './record/agent';
import step from './record/step';
import recovery from './record/recovery';
import hang from './record/hang';
import service from './record/service';
import screens from './record/screens';
import engine from './record/engine';
import core from './record/core';

export default { ...rules, ...format, ...small, ...agent, ...step, ...recovery, ...hang, ...service, ...screens, ...engine, ...core };
