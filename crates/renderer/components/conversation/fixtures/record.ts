// The page comes first: some originals read it while they load.
import './record/page';
import conversationMarkup from './record/conversation-markup';
import layoutEffects from './record/layout-effects';
import layoutMarkup from './record/layout-markup';
import pager from './record/pager';
import paging from './record/paging';
import rows from './record/rows';
import state from './record/state';

export default { ...paging, ...rows, ...pager, ...state, ...conversationMarkup, ...layoutMarkup, ...layoutEffects };
