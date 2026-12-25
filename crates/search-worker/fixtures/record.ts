// Records the map of the conversations and its regions, and what the index holds of the conversations.
import conversation from './record/conversation';
import graph from './record/graph';
import projection from './record/projection';

export default { ...graph, ...projection, ...conversation };
