import cookies from './record/cookies';
import downloads from './record/downloads';
import driving from './record/driving';
import guestPage from './record/guest-page';
import lanes from './record/lanes';
import leaves from './record/leaves';
import registry from './record/registry';
import sizes from './record/sizes';
import stores from './record/stores';

export default {
  ...cookies,
  ...downloads,
  ...driving,
  ...guestPage,
  ...lanes,
  ...leaves,
  ...registry,
  ...sizes,
  ...stores,
};
