// Records the map of the conversations and its regions, and what the index holds of the conversations, with their archive.
import archive from './record/archive';
import conversation from './record/conversation';
import graph from './record/graph';
import indexer from './record/indexer';
import projection from './record/projection';

export default { ...graph, ...projection, ...conversation, ...indexer, ...archive };
