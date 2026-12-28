// The page comes first: some originals read it while they load.
import './record/page';
import conversationMarkup from './record/conversation-markup';
import layoutEffects from './record/layout-effects';
import layoutMarkup from './record/layout-markup';
import pager from './record/pager';
import paging from './record/paging';
import rows from './record/rows';
import state from './record/state';
import virtualList from './record/virtual-list';

export default { ...paging, ...rows, ...pager, ...state, ...virtualList, ...conversationMarkup, ...layoutMarkup, ...layoutEffects };
