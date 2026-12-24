// Records the tools and screens an agent and a developer look into the app with. One file under `record/` for each kind.
import './record/no-builtin-modules';
import page from './record/page';
import tools from './record/tools';

export default { ...tools, ...page };
