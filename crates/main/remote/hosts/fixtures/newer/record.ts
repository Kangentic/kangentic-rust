// What the desktop app at d1b1d8652 does, which is newer than 0.74.0. Record it with `--original <clone>`.
import { takeAwayDisk } from '../empty-disk';
import { hostAccessNewer } from '../host-access';
import { hostingNewer } from '../hosting';
import { leavesNewer } from '../leaves';
import { adopters } from '../rejoin';
import { routingNewer } from '../routing';

takeAwayDisk();

export default { ...adopters, ...routingNewer, ...hostAccessNewer, ...hostingNewer, ...leavesNewer };
