import buffer from './record/buffer';
import processTag from './record/process_tag';
import reaps from './record/reaps';
import wsl from './record/wsl';

export default { ...buffer, ...processTag, ...reaps, ...wsl };
