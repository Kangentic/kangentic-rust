// Outside Electron the original falls back to Node's own fs. The recorder refuses the module it tries first.
import fs from 'node:fs';

export default fs;
