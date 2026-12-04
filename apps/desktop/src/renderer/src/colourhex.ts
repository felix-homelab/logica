// A colour as a person writes it, to the #rrggbb the engine takes. No window code here, so it is
// tested on its own.

/** "#3af", "3AF", "33aaff" and "#33AAFF" all become "#33aaff"; null when it is no such colour. */
export function parseHex(text: string): string | null {
  const m = /^#?([0-9a-f]{3}|[0-9a-f]{6})$/i.exec(text.trim());
  if (!m) return null;
  const h = m[1]!.toLowerCase();
  return `#${h.length === 3 ? [...h].map((c) => c + c).join('') : h}`;
}
