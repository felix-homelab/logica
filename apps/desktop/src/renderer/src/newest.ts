// Reading for a view that keeps moving (docs/development/ui.md: how the window gets its data).
// Free of the DOM, so it is tested in plain Node.

export interface Newest<T> {
  /** Asks for `t`. It is read at once when nothing is under way, else once that has come back, unless something newer was asked by then. */
  ask(t: T): void;
  /** Nothing more is read (the view is gone). */
  stop(): void;
}

/**
 * Reads the newest thing asked for, one read at a time. While the view moves with every frame,
 * a read is always under way and each answer is followed by the read for where the view is by
 * then: the picture follows the pointer at the pace the engine answers, instead of waiting for
 * the pointer to rest. `read` gets `superseded`, which says whether something newer has been
 * asked since; it must not reject.
 */
export function newest<T>(read: (t: T, superseded: () => boolean) => Promise<void>): Newest<T> {
  let next: { t: T } | null = null;
  let flying = false;
  let stopped = false;
  const pump = (): void => {
    if (flying || stopped || !next) return;
    const { t } = next;
    next = null;
    flying = true;
    void read(t, () => next !== null || stopped).finally(() => {
      flying = false;
      pump();
    });
  };
  return {
    ask(t) {
      next = { t };
      pump();
    },
    stop() {
      stopped = true;
      next = null;
    },
  };
}
