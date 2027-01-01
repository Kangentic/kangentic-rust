// First: some originals read the page while they load.
import '../../../../../../../scripts/port-record-page';
import dictation from './record/dictation';
import files from './record/files';
import graph from './record/graph';
import graphLayout from './record/graph-layout';
import logic from './record/logic';
import sections from './record/sections';

export default { ...logic, ...sections, ...graph, ...graphLayout, ...files, ...dictation };
