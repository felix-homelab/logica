// The name a new marker gets until the person gives it one (pure, tested).

/** M1, M2, …: the first number after the count of markers that is not taken. */
export function nextMarkerLabel(labels: string[]): string {
  const used = new Set(labels);
  let n = labels.length + 1;
  while (used.has(`M${n}`)) n++;
  return `M${n}`;
}
