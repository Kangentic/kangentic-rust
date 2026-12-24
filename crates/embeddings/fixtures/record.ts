// Records what the index holds beside the conversations, how it is kept up to date, and the task summaries.
import records from './record/records';
import summaries from './record/summaries';

export default { ...records, ...summaries };
