// Keeping the computer awake while a capture runs or waits for its trigger (docs/architecture.md,
// "Staying awake"). A computer that sleeps takes in no data, and a trigger that fires is lost.
import type { PowerSaveBlocker } from 'electron';

export function keepAwake(blocker: Pick<PowerSaveBlocker, 'start' | 'stop'>, changed: (on: boolean) => void) {
  let id: number | null = null;
  return {
    on: (): boolean => id !== null,
    set(wanted: boolean): void {
      if (wanted === (id !== null)) return;
      if (id === null) {
        // the system stays up; the screen may turn off
        id = blocker.start('prevent-app-suspension');
      } else {
        blocker.stop(id);
        id = null;
      }
      changed(wanted);
    },
  };
}
