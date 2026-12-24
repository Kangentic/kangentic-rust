import buffer from './record/buffer';
import darwin from './record/darwin';
import frame from './record/frame';
import linux from './record/linux';
import manager from './record/manager';
import processTag from './record/process_tag';
import reaps from './record/reaps';
import transcript from './record/transcript';
import windows from './record/windows';
import wsl from './record/wsl';

export default { ...buffer, ...darwin, ...frame, ...linux, ...manager, ...processTag, ...reaps, ...transcript, ...windows, ...wsl };
