/** What is asked again when a sign-in was saved. */
// First: the entry below brings a page of its own.
import { onItsOwnPage } from '../../../../utils/board/fixtures/record/on-its-own-page';
// It shares its helpers with other entries of that file, so it is made there.
import { afterSignInEntry } from '../../../../utils/board/fixtures/record/window';

export const afterSignInSaved = onItsOwnPage(afterSignInEntry);
