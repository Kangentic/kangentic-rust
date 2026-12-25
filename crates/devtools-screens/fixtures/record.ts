// Records the tools and screens an agent and a developer look into the app with. One file under `record/` for each kind.
import './record/no-builtin-modules';
import install from './record/install';
import page from './record/page';
import preload from './record/preload';
import screens from './record/screens';
import tools from './record/tools';
import worker from './record/worker';

export default { ...tools, ...page, ...preload, ...screens, ...worker, ...install };
