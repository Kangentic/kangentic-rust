// First: some originals read the page while they load.
import '../../../scripts/port-record-page';
import files from './record/files';
import graph from './record/graph';
import logic from './record/logic';
import sections from './record/sections';

export default { ...logic, ...sections, ...graph, ...files };
