/** What the pickers allow. The backend trims a saved list to the same numbers
 * (`SUPPORT_CE_LIMIT` in models/project.rs; the source guard compares them). */
export const SUPPORT_CE_LIMIT = 10;

/** The middle Grand seat holds the bond essence and takes one. */
export function grandSupportCeLimit(index: number): number {
  return index === 1 ? 1 : SUPPORT_CE_LIMIT;
}
