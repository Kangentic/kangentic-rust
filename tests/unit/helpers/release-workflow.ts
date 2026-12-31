import fs from 'node:fs';
import path from 'node:path';

const CHOICE = path.resolve(__dirname, '..', '..', '..', 'crates', 'main', 'program', 'src', 'identity', 'choice.rs');

/** The one workflow that may build with the released names, as the build itself knows it. So its name stands in one place. */
export const RELEASE_WORKFLOW_PATH = /^const WORKFLOW: &str = "([^"]+)";$/m.exec(fs.readFileSync(CHOICE, 'utf8').replace(/\r\n/g, '\n'))![1];
export const RELEASE_WORKFLOW = path.posix.basename(RELEASE_WORKFLOW_PATH);
