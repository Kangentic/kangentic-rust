/**
 * The cut Copy image makes around a selection on an Artifacts board.
 * A copy of the app's own function, so the demo cuts a recorded picture as the app does.
 * `tests/unit/port-demo-parts.test.ts` holds it equal to the original.
 */

/** A part of a board, in its own pixels. */
export interface PictureCrop {
  x: number;
  y: number;
  width: number;
  height: number;
}

/** Room left around a copied selection, so its edges are not cut flush. */
const CROP_MARGIN = 16;

/** The crop, widened by the margin and held inside the page. Null when nothing of it is on the page. */
export function cropOnPage(crop: PictureCrop, page: { width: number; height: number }): PictureCrop | null {
  const left = Math.max(0, Math.floor(crop.x - CROP_MARGIN));
  const top = Math.max(0, Math.floor(crop.y - CROP_MARGIN));
  const right = Math.min(page.width, Math.ceil(crop.x + crop.width + CROP_MARGIN));
  const bottom = Math.min(page.height, Math.ceil(crop.y + crop.height + CROP_MARGIN));
  return right > left && bottom > top ? { x: left, y: top, width: right - left, height: bottom - top } : null;
}
