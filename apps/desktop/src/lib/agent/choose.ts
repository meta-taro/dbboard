/**
 * Which option of a select box the words `want` name: an exact label or
 * value wins over one that starts with the words, which wins over one that
 * contains them; in a tie, the first. Null when none does.
 *
 * A select box opens a menu the operating system draws, which the agent's
 * cursor cannot reach, so "type" into one chooses the option by name
 * instead. Without it an agent could not fill in a form with a select box,
 * such as the kind of a new connection.
 */
export function pickOption(options: { label: string; value: string }[], want: string): number | null {
  const norm = (s: string) => s.replace(/\s+/g, ' ').trim().toLowerCase();
  const w = norm(want);
  if (!w) return null;
  let best: { index: number; rank: number } | null = null;
  options.forEach((o, index) => {
    const names = [norm(o.label), norm(o.value)];
    const rank = names.includes(w) ? 0 : names.some((n) => n.startsWith(w)) ? 1 : names.some((n) => n.includes(w)) ? 2 : -1;
    if (rank >= 0 && (!best || rank < best.rank)) best = { index, rank };
  });
  return (best as { index: number } | null)?.index ?? null;
}
