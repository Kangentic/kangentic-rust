/** What a walk gives a component, by names the two stages agree on. */
export type Props = Record<string, unknown>;

/** What a component on the stage tells of itself. */
export interface Told {
  /** Is heard after the step. */
  tell(name: string, value?: unknown): void;
  /** Draws the component again with these in place of the same ones of the walk. */
  change(props: Props): void;
}
