import buffer from './record/buffer';
import darwin from './record/darwin';
import linux from './record/linux';
import processTag from './record/process_tag';
import reaps from './record/reaps';
import windows from './record/windows';
import wsl from './record/wsl';

export default { ...buffer, ...darwin, ...linux, ...processTag, ...reaps, ...windows, ...wsl };
