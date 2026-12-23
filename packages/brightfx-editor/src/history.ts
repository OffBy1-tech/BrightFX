// Undo and redo. Edits to the same field in quick succession, such as a drag
// of its slider, undo as one.
export interface History<T> {
  past: T[];
  present: T;
  future: T[];
  /** What the last edit changed, and when. */
  last: { key: string; at: number } | null;
}

const MERGE_MS = 700;
const LIMIT = 200;

export const start = <T>(present: T): History<T> => ({ past: [], present, future: [], last: null });

export function edit<T>(history: History<T>, present: T, key: string, at: number): History<T> {
  if (present === history.present) return history;
  const merges = key !== "" && history.last?.key === key && at - history.last.at < MERGE_MS;
  const past = merges ? history.past : [...history.past, history.present].slice(-LIMIT);
  return { past, present, future: [], last: { key, at } };
}

export function undo<T>(history: History<T>): History<T> {
  if (!history.past.length) return history;
  return {
    past: history.past.slice(0, -1),
    present: history.past.at(-1)!,
    future: [history.present, ...history.future],
    last: null,
  };
}

export function redo<T>(history: History<T>): History<T> {
  if (!history.future.length) return history;
  const [present, ...future] = history.future;
  return { past: [...history.past, history.present], present, future, last: null };
}
