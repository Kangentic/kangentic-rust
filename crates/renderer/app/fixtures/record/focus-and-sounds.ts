/** Which terminal gets the keyboard, and when a sound plays. */
// First: the entries below bring a page of their own.
import { onItsOwnPage } from '../../../utils/board/fixtures/record/on-its-own-page';
// Their inputs come from seeds that other entries of those files use too, so they are made there.
import { topBoardTerminalEntry } from '../../../utils/board/fixtures/record/focus';
import { autoFocusEntry } from '../../../utils/board/fixtures/record/progress';
import { soundEntries } from '../../../utils/board/fixtures/record/window';

export default onItsOwnPage({ ...autoFocusEntry, ...topBoardTerminalEntry, ...soundEntries });
